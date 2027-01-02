//! The left panel: every opened file and its series, a search over them, and the boxes
//! that put a series into the plot. A file with CAN frames has a DBC tag beside its name,
//! green once a DBC decodes them. A series has an icon to process it with a script, and what
//! scripts made of it ([`crate::post`]) is listed under it, or wherever it was dragged
//! ([`crate::post::place`]). Under the row that is selected there is a line for what can be made of
//! that in the tab that is open ([`crate::post::adds`]). A right click on a file or a series gives
//! it an alias. Drawn as Carbon's tree view, extra small.
//!
//! The tree is flattened into rows, rebuilt only when what they depend on changes, and drawn
//! with `show_rows`, so a file of tens of thousands of channels scrolls as fast as one of
//! ten.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;

use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2};
use tsmodel::{Dataset, GroupId, GroupKind, SeriesInfo, Unit};

use crate::app::{Action, App, Selection, SeriesData};
use crate::carbon::{self, Button, Hint, Icon, Size};
use crate::channels::label::{Label, Shortened};
use crate::channels::list::{self, Branch, Group, GroupKey};
use crate::channels::{self, ChannelRecord, Dimension, GroupPath, ViewSpec, COLOR_PALETTE};
use crate::chrome;
use crate::colourmap::Swatch;
use crate::files::{FileId, OpenFile, SeriesKey, Status};
use crate::layout::Dragged;
use crate::names::{Aliases, Name, Named};
use crate::plot_header::{paint_dragged, paint_target, Drag};
use crate::post::adds::{Added, Adds, At, Seen};
use crate::post::place::{Places, Spot};
use crate::post::{self, Derived, MadeOf, Order, ScriptKind};
use crate::search::Pattern;
use crate::tab::Tab;
use crate::text;
use crate::tr;
use crate::units::{self, QuantityFilter};

pub mod arrange;
pub mod browser;
pub mod suggest;

/// The results to list under each series, a file's or another result, and under groups and files.
type Made = HashMap<MadeOf, Vec<SeriesKey>>;

/// How many series a thread looks through at once.
const AT_ONCE: usize = 8192;

/// Up to this many matches, a search opens every file to show them.
pub const AUTO_OPEN_BELOW: usize = 100;

/// A group opens by itself only if it has no more groups in it than this, and is not one of more
/// than this: what is opened is to be seen at a glance.
pub const AUTO_OPEN_GROUPS: usize = 8;

/// Select All asks first before it plots more than this many series.
pub const SELECT_ALL_ASK: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Filters {
    /// The unit, as [`unit_key`] gives it.
    pub unit: Option<String>,
    /// The physical quantity the series' unit is a unit of; Unknown for those whose unit
    /// nothing could be read out of.
    pub quantity: Option<QuantityFilter>,
    pub file: Option<FileId>,
    /// Only what is in this group, or in one of those in it.
    pub group: Option<(FileId, GroupId)>,
    pub case_sensitive: bool,
    pub only_plotted: bool,
    pub only_unclear: bool,
    pub hide_unplottable: bool,
    pub hide_empty: bool,
    /// Every series straight under its file, without groups.
    pub flat: bool,
}

impl Filters {
    fn narrows(&self) -> bool {
        self.unit.is_some()
            || self.quantity.is_some()
            || self.file.is_some()
            || self.group.is_some()
            || self.only_plotted
            || self.only_unclear
            || self.hide_unplottable
            || self.hide_empty
    }
}

/// What is asked about first where it is more than [`SELECT_ALL_ASK`].
#[derive(Clone, Debug, PartialEq)]
pub enum Confirm {
    /// The series Select All plots.
    Plot(Vec<SeriesKey>),
    /// Series to plot, each of these as a group.
    PlotGroups(Vec<Vec<SeriesKey>>, crate::layout::GroupMode),
    /// What a script makes of all that is called the same.
    Add(Vec<Order>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Node {
    File(FileId),
    Group(FileId, GroupId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    File {
        file: FileId,
        shown: usize,
        total: usize,
        open: bool,
    },
    Group {
        file: FileId,
        group: GroupId,
        depth: usize,
        shown: usize,
        open: bool,
    },
    /// A series of a file, or a result, below what it was made from.
    Series {
        key: SeriesKey,
        depth: usize,
        /// What its row says of it, which nothing above it does.
        label: Label,
    },

    /// A group of the channel browser: a file, a group of files, a name or a unit.
    Dim {
        dimension: Dimension,
        name: String,
        /// What [`list::Group`] says of a group of files.
        path: Option<String>,
        own: Option<(FileId, GroupId)>,
        depth: usize,
        /// How many series are in it.
        shown: usize,
        open: bool,
        file: Option<FileId>,
        id: GroupKey,
    },
    /// Where no series is listed: why not.
    Empty {
        searching: bool,
    },
}

impl Row {
    /// What it is of, and scripts can make something of.
    pub fn of(&self) -> Option<MadeOf> {
        match self {
            Row::File { file, .. } => Some(MadeOf::File(*file)),
            Row::Group { file, group, .. } => Some(MadeOf::Group(*file, *group)),
            Row::Series { key, .. } => Some((*key).into()),
            Row::Empty { .. } | Row::Dim { .. } => None,
        }
    }

    /// How far in what is listed under it is.
    fn depth_of_results(&self) -> usize {
        match self {
            Row::File { .. } | Row::Empty { .. } => 1,
            Row::Group { depth, .. } | Row::Series { depth, .. } | Row::Dim { depth, .. } => {
                depth + 1
            }
        }
    }

    /// How far in the checkbox is of what was made from it.
    pub fn left_of_results(&self) -> f32 {
        indent(self.depth_of_results())
    }
}

/// A result that is dragged by its row.
#[derive(Clone, Debug)]
pub struct Carried {
    id: FileId,
    /// Where in the tree it would go.
    pub spot: Option<Spot>,
    /// What is painted by the pointer; nothing where what it is dragged to in the tab does that.
    label: Option<Drag>,
}

#[derive(Default)]
pub struct TreeState {
    pub search: String,
    /// What the search suggests while something is typed.
    pub suggest: suggest::Suggest,
    pub filters: Filters,
    /// How the channel browser looks at the files.
    pub view: ViewSpec,
    /// Whether the open files over the search are folded away.
    pub files_folded: bool,
    /// Channels chosen together; the focus is [`App::selection`].
    pub chosen: HashSet<SeriesKey>,
    /// The series a drag from the list is carrying, in list order.
    pub drag_keys: Vec<SeriesKey>,
    /// Where a range selection began.
    pub anchor: Option<SeriesKey>,
    /// Tab values of the current dimension.
    pub tabs: Vec<String>,
    /// The groups that are open, those aside that a file has itself.
    pub open_groups: HashSet<GroupKey>,
    /// The group that is marked.
    pub marked_group: Option<GroupKey>,
    /// What is listed, whether its group is open or not.
    branch: Branch,
    /// The groups that were opened by themselves or left closed already: from then on that is up
    /// to the user.
    seen_groups: HashSet<GroupKey>,
    /// Ask the next frame to focus the search.
    pub find_search: bool,
    /// What the user opened or closed by hand of the groups that a file has itself; forgotten when
    /// the search changes, so the automatic rule applies again.
    expanded: HashMap<(FileId, GroupId), bool>,
    expanded_version: u64,
    /// What the rows were built for, and which groups were open then.
    built_for: Option<(u64, u64)>,
    last_query: Option<(String, Filters)>,
    /// What else narrowed the list, as a number.
    last_narrowing: Option<u64>,
    /// What is searched for, to mark that in the names.
    pattern: Pattern,
    pub rows: Vec<Row>,
    /// Series matching the search and filters.
    pub matches: usize,
    /// Those of them Select All plots: every one that can be plotted and is not a time.
    pub selectable: Vec<SeriesKey>,
    /// Series matching the search and filters, whether or not their group is open.
    matched: Vec<SeriesKey>,
    /// Series in the list, in the order they are drawn. Kept while the rows are taken to draw.
    listed: Vec<SeriesKey>,
    /// What waits until the user says yes, as it is so much.
    pub confirm: Option<Confirm>,
    /// What can be added to the row that is selected, under it.
    pub adds: Adds,
    /// The result that is dragged by its row.
    pub carried: Option<Carried>,
    /// The results that are under something else than their source.
    elsewhere: HashSet<FileId>,
    /// How far the list is to be scrolled in the next frame, how wide its rows are, and how far it
    /// was scrolled.
    scroll_to: Option<f32>,
    /// How tall all is that is between the options and the list, and what is below that.
    above_list: f32,
    below_list: f32,
    /// What was clicked twice, where the first click has moved it: see [`Adds::twice`].
    twice: Option<MadeOf>,
    drawn_wide: Option<f32>,
    /// What egui knows the field of the search by, once it was drawn.
    drawn_search: Option<egui::Id>,
    seen: Seen,
    /// What the pointer is on, or on what can be added to it.
    lit: Option<MadeOf>,
    pub units: Vec<(String, usize)>,
    /// What `units` were counted for: the files' state and the units set by hand.
    units_for: Option<u64>,
    /// The groups of each file that has some, and what they were written down for.
    paths: HashMap<FileId, Vec<GroupPath>>,
    /// How those are said in the rows.
    shortened: Shortened,
    paths_for: Option<u64>,
    /// Where the rows in sight were drawn last frame, for the tests.
    pub drawn: Drawn,
}

/// Where the rows in sight have what is at the left of their names -- a file's badge, a
/// group's icon, a series' checkbox -- and what a series is called there, its unit after it.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    /// The first line: the search.
    pub head: Option<Rect>,
    /// What egui knows its field by, and what that suggests: what it is, its name, and its row.
    pub search: Option<egui::Id>,
    pub suggested: Vec<(crate::typeahead::Kind, String, Rect)>,
    /// What the list is limited to, and the × that takes that off.
    pub limits: Vec<(crate::typeahead::Kind, Rect)>,
    /// The row that opens what else it goes by, and in that whether aliases are searched.
    pub options: Option<Rect>,
    pub by_alias: Option<Rect>,
    /// What is between the search and the list, as much of it as is in sight, and the list.
    pub controls: Option<Rect>,
    pub list: Option<Rect>,
    pub files: Vec<(FileId, Rect)>,
    pub groups: Vec<(FileId, GroupId, Rect)>,
    pub series: Vec<(SeriesKey, Rect, String)>,
    /// Those of them in whose name something is marked as found.
    pub marked: Vec<SeriesKey>,
    /// The AI labels before the names of what an AI had a part in.
    pub ai: Vec<(SeriesKey, Rect)>,
    /// All of the row of each file, group and series.
    pub rows: Vec<(MadeOf, Rect)>,
    /// In the KPIs tab the × that removes the KPIs of a series or a group.
    pub kpis: Vec<(MadeOf, Rect)>,
    /// Dimension nodes in sight: the group id and the whole row.
    pub dims: Vec<(GroupKey, Rect)>,
    /// The panel itself, as the window has it.
    pub panel: Option<Rect>,
    /// The open files over the search.
    pub open_files: Option<Rect>,
    /// What they are called, where a click folds them away, and the × of each in sight.
    pub open_files_head: Option<Rect>,
    pub closes: Vec<(FileId, Rect)>,
    /// What the search looks at, and what is over the list to arrange it.
    pub scopes: Vec<(Dimension, Rect)>,
    pub arrange: arrange::Drawn,
    /// The button that closes or opens all groups, and whether any is open, if there are any.
    pub fold_all: Option<(Rect, Option<bool>)>,
    /// The values there are to choose from, none being all of them, and what they are scrolled in.
    pub values: Vec<(Option<String>, Rect)>,
    pub values_in: Option<Rect>,
    /// The filters that are on, and the × that takes each off.
    pub chips: Vec<(channels::FilterChipKind, Rect)>,
    /// What is in the menu a right click opened.
    pub menu: Vec<(String, Rect)>,
    /// The dialog that asks for an alias: its field, and what leaves it and what sets it.
    pub alias: Option<[Rect; 3]>,
}

/// What a unit is filtered and grouped by: the text the file wrote, with `²` and `/`.
pub fn unit_key(unit: &Unit) -> String {
    unit_text(unit).to_owned()
}

fn unit_text(unit: &Unit) -> &str {
    unit.label()
}

impl TreeState {
    pub fn toggle(&mut self, node: Node, open: bool) {
        self.set_open(node, !open);
    }

    fn set_open(&mut self, node: Node, open: bool) {
        match node {
            Node::File(file) => self.open_group(list::file_root(file), open),
            Node::Group(file, group) => {
                self.expanded.insert((file, group), open);
                self.expanded_version += 1;
            }
        }
    }

    fn open_group(&mut self, id: GroupKey, open: bool) {
        // It is the user's from now on.
        self.seen_groups.insert(id);
        match open {
            true => self.open_groups.insert(id),
            false => self.open_groups.remove(&id),
        };
    }

    /// Whether the user's search or filters narrow the list.
    pub fn searching(&self) -> bool {
        !Pattern::new(&self.search, false).is_empty()
            || self.filters.narrows()
            || !self.view.filter.is_empty()
            || self.view.open_tabs().is_some()
    }

    /// What a group of a file is called with those it is in, where groups matter in that.
    fn path_of(&self, file: FileId, group: GroupId) -> Option<&GroupPath> {
        self.paths.get(&file)?.get(group.0 as usize)
    }

    /// Whether any group in sight is open; none if there is no group at all.
    pub fn any_open(&self) -> Option<bool> {
        let open = |row: &Row| match row {
            Row::File { open, .. } | Row::Group { open, .. } | Row::Dim { open, .. } => Some(*open),
            Row::Series { .. } | Row::Empty { .. } => None,
        };
        let any = self.rows.iter().filter_map(open).reduce(|any, open| any || open);
        any.filter(|_| self.view.is_tree())
    }

    /// The series that what is dropped brings: a row that is dragged all that are chosen with it.
    pub fn dropped(&mut self, dragged: Dragged) -> Vec<SeriesKey> {
        let with = std::mem::take(&mut self.drag_keys);
        match dragged {
            Dragged::Series(key) if with.contains(&key) => with,
            Dragged::Series(key) => vec![key],
            _ => Vec::new(),
        }
    }

    /// The series of these files, or these results, are gone.
    pub fn forget(&mut self, ids: &HashSet<FileId>) {
        let stays = |key: &SeriesKey| !ids.contains(&key.file);
        self.chosen.retain(stays);
        self.drag_keys.retain(stays);
        self.anchor = self.anchor.filter(stays);
        self.view.filter.forget(ids);
        self.expanded.retain(|(file, _), _| !ids.contains(file));
        // The groups of a file that is read anew may be others.
        self.filters.group = self.filters.group.filter(|(file, _)| !ids.contains(file));
    }

    /// Rebuild the rows if anything they depend on changed. `assigned` holds the units
    /// set by hand, which the quantity and unit filters read instead of the file's, and
    /// `aliases` what is sorted by besides the names, and found by where `by_alias` is set.
    pub fn refresh(
        &mut self,
        app_files: &[OpenFile],
        results: &[Derived],
        plotted: &[SeriesKey],
        generation: u64,
        assigned: &HashMap<SeriesKey, Unit>,
        (aliases, by_alias): (&Aliases, bool),
    ) {
        let same = |(search, filters): &(String, Filters)| {
            (search, filters) == (&self.search, &self.filters)
        };
        if !self.last_query.as_ref().is_some_and(same) {
            self.expanded.clear();
            self.open_groups.clear();
            self.marked_group = None;
            self.seen_groups.clear();
            self.last_query = Some((self.search.clone(), self.filters.clone()));
        }
        // What is found may be few now, and is opened then; what is open stays so.
        let view = &self.view;
        let narrowing = list::hashed((view.scope(), &view.filter, view.open_tabs()));
        if self.last_narrowing != Some(narrowing) {
            self.seen_groups.clear();
            self.last_narrowing = Some(narrowing);
        }
        // Assigned units can change what is counted of the units, and what the two filters of
        // units pick out; sorted, so that only the contents of the map decide.
        let mut by_hand: Vec<(&SeriesKey, &str)> =
            assigned.iter().map(|(k, u)| (k, unit_text(u))).collect();
        by_hand.sort_unstable();
        let mut h = DefaultHasher::new();
        generation.hash(&mut h);
        by_hand.hash(&mut h);
        let units_for = Some(h.finish());
        self.search.hash(&mut h);
        self.filters.hash(&mut h);
        (self.view.arranged(), narrowing).hash(&mut h);
        self.expanded_version.hash(&mut h);
        aliases.changes().hash(&mut h);
        by_alias.hash(&mut h);
        results.len().hash(&mut h);
        for d in results {
            d.id.hash(&mut h);
        }
        if self.filters.only_plotted {
            plotted.hash(&mut h);
        }
        let key = h.finish();
        // In whatever order they are: they are as good as random already.
        let open =
            |open: &HashSet<GroupKey>| open.iter().fold(0u64, |sum, id| sum.wrapping_add(*id));
        if self.built_for == Some((key, open(&self.open_groups))) {
            return;
        }
        if self.units_for != units_for {
            self.units_for = units_for;
            self.units = count_units(app_files, results, assigned);
        }
        if self.paths_for != Some(generation) {
            self.paths_for = Some(generation);
            let of = |file: &OpenFile| Some((file.id, GroupPath::all_of(file.dataset.as_ref()?)));
            self.paths = app_files.iter().filter_map(of).collect();
            self.paths.retain(|_, paths| !paths.is_empty());
            let paths = &self.paths;
            self.shortened = match paths.is_empty() {
                true => Shortened::default(),
                false => Shortened::of(app_files.iter().filter_map(|file| {
                    let series = file.dataset.as_ref()?.series.as_slice();
                    Some((series, paths.get(&file.id).map(Vec::as_slice)))
                })),
            };
        }
        self.build(app_files, results, plotted, assigned, (aliases, by_alias));
        // Some may have been opened by themselves meanwhile, and are open in the rows already.
        self.built_for = Some((key, open(&self.open_groups)));
    }

    fn build(
        &mut self,
        files: &[OpenFile],
        results: &[Derived],
        plotted: &[SeriesKey],
        assigned: &HashMap<SeriesKey, Unit>,
        (aliases, by_alias): (&Aliases, bool),
    ) {
        self.pattern = Pattern::new(&self.search, self.filters.case_sensitive);
        let (f, view, pattern) = (&self.filters, &self.view, &self.pattern);
        let (by, scope) = (view.arranged(), view.scope());
        let (no_unit, no_group) = (tr!("tree-no-unit"), GroupPath::none(tr!("tree-no-group")));
        let (paths, in_none) = (&self.paths, &no_group);
        let group_of = |file: FileId, group: Option<GroupId>| {
            let paths = paths.get(&file).zip(group);
            paths.and_then(|(paths, group)| paths.get(group.0 as usize)).unwrap_or(in_none)
        };
        let within = Within::of(f, files);
        let limit = f.file.or(within.as_ref().map(|within| within.file));
        let listed: Vec<&OpenFile> =
            files.iter().filter(|file| limit.is_none_or(|id| id == file.id)).collect();
        let names: Vec<String> = listed.iter().map(|file| file.name()).collect();

        // What was made by scripts is found as a series is, and keeps what it is under in the list
        // then, whether that is found or not.
        let places = Places::of(files, results);
        self.elsewhere =
            results.iter().filter(|d| places.under(d.id) != Some(d.source)).map(|d| d.id).collect();
        let (filter, elsewhere) = (&view.filter, &self.elsewhere);
        let found_result = |d: &&Derived| {
            let (s, key) = (&d.dataset.series[0], d.key());
            let unit = assigned.get(&key).unwrap_or(&s.unit);
            // Itself, and all it is under; the last of those is of a file.
            let up = |of: &MadeOf| places.under(of.file());
            let ways = std::iter::successors(Some(key.into()), up).take(results.len() + 1);
            let ways: Vec<MadeOf> = ways.collect();
            let root = ways.last().copied().unwrap_or(key.into());
            let Some(at) = listed.iter().position(|file| file.id == root.file()) else {
                return false;
            };
            let record = ChannelRecord {
                file_name: &names[at],
                file_alias: aliases.of(Named::File(root.file())),
                alias: aliases.of(Named::Series(key)),
                ..record_of(
                    key,
                    s,
                    unit,
                    no_unit,
                    group_of(root.file(), group_of_source(files, root)),
                )
            };
            let called = ChannelRecord { name: &listed_as(d, elsewhere), ..record };
            let mut above = ways.iter().filter_map(|of| of.series());
            let hidden = above.clone().any(|key| filter.hides(key));
            !hidden
                && above.any(|key| filter.accepts_channel(key))
                // One of a series goes where that goes; of a file it is for itself.
                && (root.series().is_some()
                    || record.matches_values(filter) && view.accepts_tab(&record))
                && within.as_ref().is_none_or(|within| within.has(files, root))
                && passes(f, &d.dataset, s, key, unit, plotted, d.handle.is_some())
                && [record, called].iter().any(|r| r.matches_query(pattern, scope, by_alias))
        };
        let found: HashSet<FileId> = results.iter().filter(found_result).map(|d| d.id).collect();
        let mut made = Made::new();
        let roots: HashSet<MadeOf> = results.iter().filter_map(|d| places.under(d.id)).collect();
        for of in roots.into_iter().filter(|of| places.under(of.file()).is_none()) {
            keep(&mut made, results, &places, &found, of);
        }

        // In parallel where there are many: a file may hold hundreds of thousands, and they are gone
        // through with every key typed.
        let mut parts: Vec<Part<'_>> = Vec::new();
        for (file, name) in listed.iter().zip(&names) {
            let Some(ds) = &file.dataset else { continue };
            let of = |series| Part { file: file.id, name, ds, series };
            parts.extend(ds.series.chunks(AT_ONCE).map(of));
        }
        type Known<'a> = (&'a HashMap<SeriesKey, Unit>, &'a Aliases, &'a str);
        fn of_part<'a>(
            part: &Part<'a>,
            (assigned, aliases, no_unit): Known<'a>,
            group_of: impl Fn(FileId, Option<GroupId>) -> &'a GroupPath,
            keep: impl Fn(&Part<'a>, &SeriesInfo, &Unit, &mut ChannelRecord<'a>) -> bool,
        ) -> Vec<ChannelRecord<'a>> {
            let of_series = |s: &'a SeriesInfo| {
                let key = SeriesKey { file: part.file, series: s.id };
                let unit = assigned.get(&key).unwrap_or(&s.unit);
                let mut record = ChannelRecord {
                    file_name: part.name,
                    file_alias: aliases.of(Named::File(part.file)),
                    alias: aliases.of(Named::Series(key)),
                    ..record_of(key, s, unit, no_unit, group_of(part.file, s.group))
                };
                keep(part, s, unit, &mut record).then_some(record)
            };
            part.series.iter().filter_map(of_series).collect()
        }
        let keep =
            |part: &Part<'_>, s: &SeriesInfo, unit: &Unit, record: &mut ChannelRecord<'_>| {
                if within.as_ref().is_some_and(|within| !within.holds(s)) {
                    return false;
                }
                record.matched = filter.accepts_channel(record.key)
                    && passes(f, part.ds, s, record.key, unit, plotted, true)
                    && record.matches_query(pattern, scope, by_alias);
                let there = record.matched || made.contains_key(&record.key.into());
                there && record.matches_values(filter)
            };
        let of = (assigned, aliases, no_unit);
        let mut records =
            tsmodel::parallel_map(&parts, |part| of_part(part, of, group_of, keep)).concat();

        // The values to choose from are those that the search leaves, and what is chosen already: that
        // is to be seen, or nobody could say why nothing else is listed.
        self.tabs = Vec::new();
        if let Some(dimension) = by.tabs {
            self.tabs = channels::tab_values(&records, dimension);
            let chosen = view.tab_selection.iter().filter(|value| !self.tabs.contains(value));
            let chosen: Vec<String> = chosen.cloned().collect();
            self.tabs.splice(0..0, chosen);
            records.retain(|record| view.accepts_tab(record));
        }
        list::sort(&mut records, &by);
        // A file is listed whether anything is found in it or not, unless it is files that are chosen.
        let shows = |name: &str| {
            let open = view.open_tabs().filter(|(of, _)| *of == Dimension::File);
            filter.accepts(Dimension::File, name)
                && open.is_none_or(|(_, open)| open.iter().any(|is| is == name))
        };
        let called = listed.iter().zip(&names).map(|(file, name)| (file.id, name.as_str()));
        let called: Vec<(FileId, &str)> = called.filter(|(_, name)| shows(name)).collect();
        let branch = list::arranged(&records, &by, &called);

        // What is found, each with the results under it. Of KPIs there is nothing to plot.
        let kpis: HashSet<FileId> =
            results.iter().filter(|d| d.kind == ScriptKind::Kpi).map(|d| d.id).collect();
        let of_it = |of: MadeOf| {
            let mut all = Vec::new();
            with_made(&made, of, &mut all);
            all.retain(|key| found.contains(&key.file));
            all
        };
        let of_files = made.keys().filter(|of| of.series().is_none());
        let mut matches: usize = of_files.map(|of| of_it(*of).len()).sum();
        let (mut selectable, mut matched) = (Vec::new(), Vec::with_capacity(records.len()));
        for record in &records {
            matched.push(record.key);
            matches += usize::from(record.matched);
            if record.matched && record.is_channel {
                selectable.push(record.key);
            }
            if !made.is_empty() {
                let of_it = of_it(record.key.into());
                matches += of_it.len();
                selectable.extend(of_it.into_iter().filter(|key| !kpis.contains(&key.file)));
            }
        }
        let results = results.iter().filter(|d| found.contains(&d.id));
        let suggested = self.suggestions(&listed, &records, results, by_alias.then_some(aliases));
        (self.matches, self.selectable, self.matched) = (matches, selectable, matched);
        self.suggest.list = suggested;
        self.branch = branch;
        if self.view.is_tree() {
            let (searching, matches) = (self.searching(), self.matches);
            let (open, seen) = (&mut self.open_groups, &mut self.seen_groups);
            AutoOpen { files, searching, matches, open, seen }.groups(&self.branch, true);
        }

        // Of files alone their groups are an option, and with groups chosen under them they are there.
        let groups = by.groups();
        let nested =
            list::of_own_groups(&groups) || groups == [Dimension::File] && !self.filters.flat;
        let by_name = by.sorts().contains(&Dimension::Group).then_some(by.descending);
        let (searching, rows, made) = (self.searching(), Vec::new(), &made);
        let label = list::label(&by, called.len(), nested);
        let mut rows = Rows { state: self, files, made, label, nested, by_name, searching, rows };
        rows.all();
        let rows = rows.rows;
        let keys = rows.iter().filter_map(|row| match row {
            Row::Series { key, .. } => Some(*key),
            _ => None,
        });
        self.listed = keys.collect();
        self.rows = rows;
    }

    /// What the search could be for, of the `files` that are listed and the `records` and results
    /// it found.
    fn suggestions<'a>(
        &self,
        files: &[&OpenFile],
        records: &[ChannelRecord<'_>],
        results: impl Iterator<Item = &'a Derived>,
        aliases: Option<&Aliases>,
    ) -> Vec<suggest::Suggestion> {
        use crate::typeahead::Kind;
        let (pattern, scope) = (&self.pattern, self.view.scope());
        if pattern.is_empty() {
            return Vec::new();
        }
        // With none of the three chosen the text is sought in all of them, and so is what it could
        // be.
        let seeks = |dimension| scope.is_none_or(|scope| scope == dimension);
        let of_part = |part: &&[ChannelRecord<'_>]| {
            let (mut channels, mut units) =
                (suggest::Matches::default(), suggest::Found::default());
            for record in part.iter().filter(|record| record.matched) {
                let alias = record.alias.filter(|_| aliases.is_some());
                // Where all is searched it can be its file or its unit that was found.
                let named = match scope {
                    None => Name::found(pattern, alias, record.name, true),
                    Some(scope) => scope == Dimension::Channel,
                };
                if named {
                    channels.offer(pattern, alias, record.name);
                }
                if seeks(Dimension::Unit) && pattern.matches(record.unit) {
                    units.offer(pattern, record.unit, || (), |()| {});
                }
            }
            (channels, units)
        };
        let parts: Vec<&[ChannelRecord<'_>]> = records.chunks(AT_ONCE).collect();
        let (mut channels, mut units) = (suggest::Matches::default(), suggest::Found::default());
        for (of_channels, of_units) in tsmodel::parallel_map(&parts, of_part) {
            channels.and(of_channels);
            units.and(of_units, |(), ()| {});
        }
        for d in results.filter(|_| seeks(Dimension::Channel)) {
            let alias = aliases.and_then(|aliases| aliases.of(Named::Series(d.key())));
            let name = &d.dataset.series[0].name;
            if Name::found(pattern, alias, name, true) {
                channels.offer(pattern, alias, name);
            }
        }
        let suggested = |(_, name, ()): (_, String, ())| {
            let marks = pattern.find(&name)?;
            let does = suggest::Does::Search(crate::search::quoted(&name));
            let typed = suggest::Does::Search(self.search.trim().to_owned());
            let (kind, name) = (Kind::Unit, Name::plain(name));
            (does != typed).then_some(suggest::Suggestion { kind, name, marks, does })
        };
        let mut units: Vec<_> = units.kept.into_iter().filter_map(suggested).collect();
        if scope == Some(Dimension::Unit) {
            return units;
        }
        let of = [seeks(Dimension::Group) && self.view.has_groups, seeks(Dimension::File)];
        let mut list = channels.best(pattern, &self.search, (files, of), None, aliases);
        // Some of the units too, in the room the others leave or give up.
        units.truncate(UNITS_AMONG_ALL.max(suggest::MOST.saturating_sub(list.len())));
        list.truncate(suggest::MOST - units.len().min(suggest::MOST));
        list.extend(units);
        list
    }

    /// The groups of a series for its row, no longer than they have to be to tell it from others.
    fn groups_of(&self, key: SeriesKey, s: &SeriesInfo) -> Option<String> {
        let way = self.paths.get(&key.file)?.get(s.group?.0 as usize)?;
        self.shortened.said(way, &s.name)
    }

    /// What the search found of a name, where that is of a channel or of a file: `aliases`, whether
    /// it looks at those.
    fn marks(&self, dimension: Dimension, name: &Name, aliases: bool) -> Vec<Range<usize>> {
        if self.pattern.is_empty() || self.view.scope().is_some_and(|scope| scope != dimension) {
            return Vec::new();
        }
        let from = if aliases { 0 } else { name.after_the_alias() };
        let marks = self.pattern.find(&name.text()[from..]).unwrap_or_default();
        marks.into_iter().map(|r| r.start + from..r.end + from).collect()
    }
}

/// Some of the series of a file, and what that is called.
struct Part<'a> {
    file: FileId,
    name: &'a str,
    ds: &'a Dataset,
    series: &'a [SeriesInfo],
}

/// What is known of a series by itself.
fn record_of<'a>(
    key: SeriesKey,
    s: &'a SeriesInfo,
    unit: &'a Unit,
    no_unit: &'a str,
    group: &'a GroupPath,
) -> ChannelRecord<'a> {
    ChannelRecord {
        key,
        file_name: "",
        file_alias: None,
        name: &s.name,
        alias: None,
        comment: s.comment.as_deref(),
        group,
        unit: unit_or(unit, no_unit),
        unit_ucum: unit.ucum.as_deref(),
        is_channel: s.dtype.is_plottable() && !s.is_master,
        matched: true,
    }
}

/// The group that a script's source is in, or is.
fn group_of_source(files: &[OpenFile], source: MadeOf) -> Option<GroupId> {
    match source {
        MadeOf::File(_) => None,
        MadeOf::Group(_, group) => Some(group),
        MadeOf::Series(key) => {
            let file = files.iter().find(|file| file.id == key.file)?;
            file.dataset.as_ref()?.series(key.series)?.group
        }
    }
}

/// What a unit is listed as: one that is none has a name there too.
fn unit_or<'a>(unit: &'a Unit, no_unit: &'a str) -> &'a str {
    Some(unit_text(unit)).filter(|unit| !unit.trim().is_empty()).unwrap_or(no_unit)
}

/// How many series there are of each unit, over every file, for the filter's list; units set by
/// hand count as the file's.
fn count_units(
    files: &[OpenFile],
    results: &[Derived],
    assigned: &HashMap<SeriesKey, Unit>,
) -> Vec<(String, usize)> {
    let mut units: HashMap<&str, usize> = HashMap::new();
    for file in files {
        let Some(ds) = &file.dataset else { continue };
        for s in &ds.series {
            let key = SeriesKey { file: file.id, series: s.id };
            *units.entry(unit_text(assigned.get(&key).unwrap_or(&s.unit))).or_default() += 1;
        }
    }
    for d in results {
        let unit = assigned.get(&d.key()).unwrap_or(&d.dataset.series[0].unit);
        *units.entry(unit_text(unit)).or_default() += 1;
    }
    let mut units: Vec<_> = units.into_iter().map(|(u, n)| (u.to_owned(), n)).collect();
    units.sort();
    units
}

/// What a result is called in its row: after its script, where it is under its source.
fn listed_as(d: &Derived, elsewhere: &HashSet<FileId>) -> String {
    match elsewhere.contains(&d.id) {
        true => d.dataset.series[0].name.clone(),
        false => d.label(),
    }
}

/// How many units are suggested at the least where a search looks everywhere, if that many match.
const UNITS_AMONG_ALL: usize = 3;

/// Take in the results under something that were found, or have something under them that was.
fn keep(
    made: &mut Made,
    results: &[Derived],
    places: &Places,
    found: &HashSet<FileId>,
    of: MadeOf,
) {
    for d in places.listed(results, of) {
        let own = d.key().into();
        keep(made, results, places, found, own);
        if found.contains(&d.id) || made.contains_key(&own) {
            made.entry(of).or_default().push(d.key());
        }
    }
}

/// All that was made from something, and from that, as it is listed.
fn with_made(made: &Made, of: MadeOf, into: &mut Vec<SeriesKey>) {
    for key in made.get(&of).into_iter().flatten() {
        into.push(*key);
        with_made(made, (*key).into(), into);
    }
}

/// Puts what is listed into rows, from the top down.
struct Rows<'a> {
    state: &'a TreeState,
    files: &'a [OpenFile],
    made: &'a Made,
    label: Label,
    /// Whether the groups that a file has itself are under it, and where they are sorted by their
    /// names whether the other way round.
    nested: bool,
    by_name: Option<bool>,
    searching: bool,
    rows: Vec<Row>,
}

/// The groups that a file has itself, with what is listed in them.
struct Own<'a> {
    file: FileId,
    series: HashMap<Option<GroupId>, Vec<SeriesKey>>,
    groups: HashMap<Option<GroupId>, Vec<GroupId>>,
    /// How many series are in each, and in those in it. Without an entry there is nothing.
    count: HashMap<GroupId, usize>,
    made: &'a Made,
}

impl Own<'_> {
    /// Those in a group, or at the top, that are listed.
    fn within(&self, group: Option<GroupId>) -> Vec<GroupId> {
        let groups = self.groups.get(&group).into_iter().flatten().copied();
        groups.filter(|group| self.count.contains_key(group)).collect()
    }

    /// Count what is in a group. One that only has results is listed too.
    fn count(&mut self, group: GroupId) -> Option<usize> {
        let within = self.groups.get(&Some(group)).cloned().unwrap_or_default();
        let below: Vec<usize> = within.into_iter().filter_map(|group| self.count(group)).collect();
        let own = self.series.get(&Some(group)).map_or(0, Vec::len);
        let there = own > 0
            || !below.is_empty()
            || self.made.contains_key(&MadeOf::Group(self.file, group));
        let count = own + below.into_iter().sum::<usize>();
        if there {
            self.count.insert(group, count);
        }
        there.then_some(count)
    }
}

impl<'a> Rows<'a> {
    /// All there is. What was made of files and their groups comes first where those have no row.
    fn all(&mut self) {
        let branch = &self.state.branch;
        if !branch.groups().iter().any(|group| group.file.is_some()) {
            let of_a_file = |of: &MadeOf| match *of {
                MadeOf::File(file) => Some((file, None, *of)),
                MadeOf::Group(file, group) => Some((file, Some(group.0), *of)),
                MadeOf::Series(_) => None,
            };
            let mut roots: Vec<_> = self.made.keys().filter_map(of_a_file).collect();
            roots.sort_by_key(|(file, group, _)| (*file, *group));
            for key in roots.into_iter().flat_map(|(.., of)| &self.made[&of]) {
                let label = Label::of(&[Dimension::Channel, Dimension::File, Dimension::Unit]);
                self.rows.push(Row::Series { key: *key, depth: 0, label });
                self.results((*key).into(), 1);
            }
        }
        self.branch(branch, 0);
        // Until they are read nobody knows what is in them.
        let known = |file: &OpenFile| !matches!(file.status, Status::Opening);
        if self.rows.is_empty() && self.files.iter().any(known) {
            self.rows.push(Row::Empty { searching: self.searching });
        }
    }

    fn branch(&mut self, branch: &'a Branch, depth: usize) {
        branch.series().iter().for_each(|key| self.series(*key, depth));
        for group in branch.groups() {
            match group.file.filter(|_| depth == 0) {
                Some(file) => self.file(group, file),
                None => self.group(group, depth),
            }
        }
    }

    fn group(&mut self, group: &'a Group, depth: usize) {
        let &Group { id, dimension, file, own, count: shown, .. } = group;
        let open = self.state.open_groups.contains(&id);
        let (name, path) = (group.name.clone(), group.path.clone());
        self.rows.push(Row::Dim { dimension, name, path, own, depth, shown, open, file, id });
        if open {
            self.branch(&group.below, depth + 1);
        }
    }

    fn file(&mut self, group: &'a Group, file: FileId) {
        let Some(of) = self.files.iter().find(|f| f.id == file) else { return };
        let total = of.dataset.as_ref().map_or(0, |ds| ds.series.len());
        let open = of.dataset.is_some() && self.state.open_groups.contains(&group.id);
        self.rows.push(Row::File { file, shown: group.count, total, open });
        let Some(ds) = of.dataset.as_ref().filter(|_| open) else { return };
        let before = self.rows.len();
        self.results(MadeOf::File(file), 1);
        if self.nested && !ds.groups.is_empty() {
            self.own_groups(ds, file, &group.below.keys());
        } else {
            for g in &ds.groups {
                self.results(MadeOf::Group(file, g.id), 1);
            }
            self.branch(&group.below, 1);
        }
        if self.rows.len() == before {
            self.rows.push(Row::Empty { searching: total > 0 });
        }
    }

    /// The groups of a file with these series in them, and before those the series in none.
    fn own_groups(&mut self, ds: &Dataset, file: FileId, keys: &[SeriesKey]) {
        let (series, groups, count) = Default::default();
        let mut own = Own { file, series, groups, count, made: self.made };
        for key in keys {
            let group = ds.series(key.series).and_then(|s| s.group);
            own.series.entry(group).or_default().push(*key);
        }
        for g in &ds.groups {
            own.groups.entry(g.parent).or_default().push(g.id);
        }
        if let Some(turned) = self.by_name {
            for groups in own.groups.values_mut() {
                groups.sort_by_cached_key(|id| ds.group(*id).map(|g| g.name.to_lowercase()));
                if turned {
                    groups.reverse();
                }
            }
        }
        for group in own.groups.get(&None).cloned().unwrap_or_default() {
            own.count(group);
        }
        for key in own.series.remove(&None).unwrap_or_default() {
            self.series(key, 1);
        }
        let top = own.within(None);
        for &group in &top {
            self.own_group(&own, group, 1, top.len());
        }
    }

    /// One of them, `beside` so many.
    fn own_group(&mut self, own: &Own<'_>, group: GroupId, depth: usize, beside: usize) {
        let (file, shown) = (own.file, own.count[&group]);
        let within = own.within(Some(group));
        let few = match self.searching {
            true => self.state.matches < AUTO_OPEN_BELOW,
            false => shown <= AUTO_OPEN_BELOW && within.len().max(beside) <= AUTO_OPEN_GROUPS,
        };
        let open = self.state.expanded.get(&(file, group)).copied().unwrap_or(few);
        self.rows.push(Row::Group { file, group, depth, shown, open });
        if !open {
            return;
        }
        self.results(MadeOf::Group(file, group), depth + 1);
        for key in own.series.get(&Some(group)).into_iter().flatten() {
            self.series(*key, depth + 1);
        }
        for &inner in &within {
            self.own_group(own, inner, depth + 1, within.len());
        }
    }

    /// A series, with what was made from it below it.
    fn series(&mut self, key: SeriesKey, depth: usize) {
        self.rows.push(Row::Series { key, depth, label: self.label });
        self.results(key.into(), depth + 1);
    }

    /// The rows of what was made from something, each with what was made from that below it.
    fn results(&mut self, of: MadeOf, depth: usize) {
        for key in self.made.get(&of).into_iter().flatten() {
            let label = Label::of(&[Dimension::Channel, Dimension::Unit]);
            self.rows.push(Row::Series { key: *key, depth, label });
            self.results((*key).into(), depth + 1);
        }
    }
}

/// The group the list is limited to, and those in it.
struct Within {
    file: FileId,
    groups: HashSet<GroupId>,
}

impl Within {
    fn of(f: &Filters, files: &[OpenFile]) -> Option<Within> {
        let (file, group) = f.group?;
        let ds = files.iter().find(|x| x.id == file)?.dataset.as_ref()?;
        let mut below: HashMap<GroupId, Vec<GroupId>> = HashMap::new();
        for g in &ds.groups {
            if let Some(parent) = g.parent {
                below.entry(parent).or_default().push(g.id);
            }
        }
        let (mut groups, mut next) = (HashSet::new(), vec![group]);
        while let Some(group) = next.pop() {
            if groups.insert(group) {
                next.extend(below.get(&group).into_iter().flatten());
            }
        }
        Some(Within { file, groups })
    }

    /// Whether what something was made of is in it.
    fn has(&self, files: &[OpenFile], of: MadeOf) -> bool {
        of.file() == self.file
            && match of {
                MadeOf::File(_) => false,
                MadeOf::Group(_, group) => self.groups.contains(&group),
                MadeOf::Series(key) => {
                    let file = files.iter().find(|file| file.id == key.file);
                    let ds = file.and_then(|file| file.dataset.as_ref());
                    ds.and_then(|ds| ds.series(key.series)).is_some_and(|s| self.holds(s))
                }
            }
    }

    /// Whether a series of its file is in it.
    fn holds(&self, s: &SeriesInfo) -> bool {
        s.group.is_some_and(|group| self.groups.contains(&group))
    }
}

/// Whether a series passes the filters. `unit` is the one in force, the file's or the one set by
/// hand; `known`, whether its samples are there to be counted.
fn passes(
    f: &Filters,
    ds: &Dataset,
    s: &SeriesInfo,
    key: SeriesKey,
    unit: &Unit,
    plotted: &[SeriesKey],
    known: bool,
) -> bool {
    if f.unit.as_ref().is_some_and(|u| *u != unit_key(unit)) {
        return false;
    }
    if let Some(q) = &f.quantity {
        let holds = match q {
            QuantityFilter::Unknown => units::classify(unit).is_none(),
            QuantityFilter::Measure(m) => units::classify(unit) == Some(*m),
        };
        if !holds {
            return false;
        }
    }
    if f.hide_unplottable && !s.dtype.is_plottable() {
        return false;
    }
    if f.hide_empty && known && s.len == 0 {
        return false;
    }
    if f.only_unclear && !ds.time_base(s.time_base).is_some_and(|t| t.confidence.needs_attention())
    {
        return false;
    }
    !f.only_plotted || plotted.contains(&key)
}

// --- drawing --------------------------------------------------------------------------------

/// A row's height: Carbon's extra small tree node.
pub(crate) const ROW_H: f32 = 24.0;
/// What each level of the tree is indented by.
const INDENT: f32 = 16.0;
/// Between a series' name and its unit.
const UNIT_GAP: f32 = 8.0;
/// Before the caret, at the left of a file.
const PAD: f32 = 8.0;
/// The bar at the left of the row that is selected.
pub(crate) const MARK_W: f32 = 4.0;
/// The panel's margins at the left and the right, which the search reaches over.
pub const MARGIN: f32 = 8.0;
/// What the options leave of the panel's height for the list, which is a few rows, and what they have
/// at the least. All that is over the list leaves it fewer.
const LEFT_FOR_LIST: f32 = 5.0 * ROW_H;
const LEFT_FOR_OPTIONS: f32 = 3.0 * ROW_H;
const LEAST_FOR_LIST: f32 = 3.0 * ROW_H;
/// Between what is scrolled and the list, which is scrolled too.
const BETWEEN_BARS: f32 = 8.0;
/// A caret, and what is between it and the icon.
const CARET: f32 = 16.0 + 4.0;

/// Where the icons of a level are: 16 px, in the middle of the row. The badge of a file and
/// the checkboxes of the series right below it are in one column, and so are the icon of a
/// group and the checkboxes in it.
fn icon_rect(row: Rect, level: usize) -> Rect {
    let x = row.left() + indent(level);
    Rect::from_min_size(egui::pos2(x, row.center().y - 8.0), Vec2::splat(16.0))
}

fn indent(level: usize) -> f32 {
    PAD + CARET + level as f32 * INDENT
}

/// Where a row's name begins, after its icon.
fn after(icon: Rect) -> f32 {
    icon.right() + 8.0
}

/// Keep how tall something was drawn, for what has to leave the room for it. It does so the next time.
fn measured(ui: &Ui, kept: &mut f32, tall: f32) {
    if (*kept - tall).abs() > 0.5 {
        *kept = tall;
        ui.ctx().request_repaint();
    }
}

/// What is between the search and the list. In a low window the options are scrolled, and in one as
/// low as it can be all of it, for some of the list and what is below it to be there.
fn controls(ui: &mut Ui, app: &mut App) {
    let bottom = ui.max_rect().bottom() - app.tree.below_list;
    let most = (bottom - ui.cursor().top() - LEAST_FOR_LIST - BETWEEN_BARS).max(ROW_H);
    let area = egui::ScrollArea::vertical().max_height(most).min_scrolled_height(0.0);
    let area = area.auto_shrink([false, true]).id_salt("tree controls");
    let shown = area.show_viewport(ui, |ui, sight| {
        browser::arranges(ui, app);
        // From where it is when nothing is scrolled.
        let head = ui.cursor().top() + sight.top() + carbon::ACCORDION_ROW;
        let most = (bottom - head - app.tree.above_list - LEFT_FOR_LIST).max(LEFT_FOR_OPTIONS);
        let more = carbon::accordion(tr!("tree-options")).id_salt("tree options").no_line();
        let options = |ui: &mut Ui| {
            let area = egui::ScrollArea::vertical().max_height(most);
            area.id_salt("tree options scrolled").show(ui, |ui| options(ui, app));
        };
        let head = more.show(ui, options).0.rect;
        app.tree.drawn.options = Some(head);
        let top = ui.cursor().top();
        browser::views(ui, app);
        browser::chips(ui, app);
        measured(ui, &mut app.tree.above_list, ui.cursor().top() - top);
    });
    let (sight, tall) = (shown.inner_rect, shown.content_size.y);
    let sight = sight.with_max_y(sight.bottom().min(sight.top() + tall));
    app.tree.drawn.controls = Some(sight);
    if tall > sight.height() + 0.5 {
        // Its scroll bar and that of the list would be taken for one.
        ui.add_space(BETWEEN_BARS);
    }
}

pub fn show(ui: &mut Ui, app: &mut App) {
    app.tree.drawn = Drawn::default();
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
        app.tree.find_search = true;
    }
    if ui.input(|i| !i.pointer.any_down() && !i.pointer.any_released()) {
        // A drag that was called off, or ended where nothing takes it.
        app.tree.drag_keys.clear();
    }
    app.tree.view.has_groups = app.has_groups();
    browser::open_files(ui, app);
    let (head, keys) = search_field(ui, app);
    suggest::limits(ui, app);
    ui.add_space(8.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    controls(ui, app);

    let plotted = app.plotted_here();
    let results = &app.post.results;
    let (units, aliases) = (&app.unit_overrides, &app.aliases);
    let by_alias = app.settings.search_aliases;
    app.tree.refresh(&app.files, results, &plotted, app.generation, units, (aliases, by_alias));
    suggest::menu(ui, app, head, keys);
    enter_plots(ui, app);

    let t = carbon::of(ui);
    let bottom = egui::Panel::bottom("tree bottom")
        .frame(
            egui::Frame::new()
                .fill(t.background)
                .inner_margin(egui::Margin { top: 8, ..Default::default() }),
        )
        .show(ui, |ui| {
            if app.tree.searching() {
                let total: usize = app
                    .files
                    .iter()
                    .filter_map(|f| f.dataset.as_ref())
                    .map(|d| d.series.len())
                    .sum();
                let total = total + app.post.results.len();
                let text = tr!("tree-count", shown = app.tree.matches, all = total);
                ui.label(carbon::numbers_in(&text, carbon::LABEL, t.text_secondary));
                ui.add_space(4.0);
            }
            let kpis = app.on_kpis();
            let (any, hint) = match app.on_a_page() {
                _ if kpis => (app.kpi.pages.active().root.is_some(), tr!("tree-remove-all-tables")),
                true => (!plotted.is_empty(), tr!("tree-remove-all-page")),
                false => (
                    !plotted.is_empty() || !app.geo.on_map().is_empty(),
                    tr!("tree-remove-all-plots"),
                ),
            };
            if ui
                .add_enabled(
                    any,
                    Button::secondary(tr!("tree-remove-all")).width(ui.available_width()),
                )
                .hint(hint)
                .clicked()
            {
                app.act(Action::RemoveAll);
            }
        });
    // How much there is of it is known once it is drawn, and the next time it is seen.
    measured(ui, &mut app.tree.below_list, bottom.response.rect.height());
    confirm_many(ui, app);

    if app.files.is_empty() {
        empty(ui, app);
        return;
    }

    let rows = std::mem::take(&mut app.tree.rows);
    let mut adds = std::mem::take(&mut app.tree.adds);
    let list = ui.available_rect_before_wrap();
    // As wide as the rows were, beside the scroll bar.
    let wide = app.tree.drawn_wide.unwrap_or(list.width());
    let seen_of = match app.tree.scroll_to {
        Some(offset) => Seen { offset, ..app.tree.seen },
        None => app.tree.seen,
    };
    app.tree.scroll_to = adds.refresh(ui, app, &rows, wide, seen_of).or(app.tree.scroll_to);
    app.tree.lit = adds.lit();
    let mut added = Added::default();
    let mut seen: Vec<(usize, Rect)> = Vec::new();
    // Set out here too: the scroll area takes each row to be as tall as a row and this gap,
    // and laid out closer than that the last rows of a long list were out of its reach.
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut area = egui::ScrollArea::vertical().auto_shrink(false).id_salt("tree rows");
    // Never over the buttons below it, be the window as low as it can be.
    area = area.min_scrolled_height(0.0);
    if let Some(offset) = app.tree.scroll_to.take() {
        area = area.vertical_scroll_offset(offset);
    }
    let mut twice = app.tree.twice.take();
    let shown = area.show_rows(ui, ROW_H, adds.total(rows.len()), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for line in range {
            let size = Vec2::new(ui.available_width(), ROW_H);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            match adds.at(line) {
                At::Row(row) => {
                    // What is said of a row is above it: right under it is what can be added.
                    carbon::say_above(ui.ctx(), true);
                    let of = rows[row].of();
                    let again = of.is_some() && twice.take_if(|twice| Some(*twice) == of).is_some();
                    draw_row(ui, app, &rows[row], rect, again);
                    carbon::say_above(ui.ctx(), false);
                    seen.push((row, rect));
                }
                At::Adds(line) => adds.show(ui, app, &rows, line, rect, &mut added),
            }
        }
        // The row does what a second click does when it is drawn next.
        if let Some(of) = adds.twice(ui) {
            app.tree.twice = Some(of);
            ui.ctx().request_repaint();
        }
    });
    let inner = shown.inner_rect;
    app.tree.drawn_wide = Some(inner.width());
    app.tree.drawn.list = Some(inner);
    app.tree.drawn.rows =
        seen.iter().filter_map(|(row, rect)| Some((rows[*row].of()?, *rect))).collect();

    let seen_of = Seen { offset: shown.state.clamped_offset().y, tall: inner.height() };
    let pointer = ui.input(|i| i.pointer.latest_pos()).filter(|p| inner.contains(*p));
    let top = |p: egui::Pos2| p.y - inner.top() + seen_of.offset;
    let line = pointer.map(|p| (top(p) / ROW_H) as usize);
    let line = line.filter(|line| *line < adds.total(rows.len()));
    let free = |p: &egui::Pos2| ui.ctx().layer_id_at(*p).is_none_or(|layer| layer == ui.layer_id());
    let on = line.filter(|_| pointer.as_ref().is_some_and(free));
    app.tree.seen = seen_of;
    app.tree.scroll_to = adds.follow(ui, on, seen_of);
    app.post.last.adds = added.adds;
    if let Some((items, says)) = added.menu {
        (app.post.last.items, app.post.last.says) = (items, says);
    }
    if added.wants {
        app.want_scripts();
    }
    carry(ui, app, &rows, &seen, inner, seen_of.offset);
    (app.tree.rows, app.tree.adds) = (rows, adds);
    for act in added.acts {
        app.act(act);
    }
}

/// How near to the ends of the list what is dragged scrolls it, and how fast.
const NEAR: f32 = 20.0;
const SCROLLS: f32 = 300.0;
/// The part of a row at its top and at its bottom where something is dropped beside it.
const BESIDE: f32 = 0.3;

/// Show where a result that is dragged would go in the list, and put it there once it is let go.
fn carry(ui: &Ui, app: &mut App, rows: &[Row], seen: &[(usize, Rect)], list: Rect, offset: f32) {
    let Some(mut carried) = app.tree.carried.take() else { return };
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        return;
    }
    let pointer = ui.input(|i| i.pointer.latest_pos());
    let over = pointer.filter(|p| list.contains(*p));
    let on = over.and_then(|p| seen.iter().find(|(_, rect)| rect.contains(p)).map(|on| (p, on)));
    let aim = on.and_then(|(p, &(row, rect))| {
        let of = rows[row].of()?;
        let part = (p.y - rect.top()) / rect.height();
        // Beside a result; but under one that has some of its own there is the first of those.
        let result = of.series().filter(|key| app.result(key.file).is_some());
        let depth = |row: &Row| row.depth_of_results();
        let has = rows.get(row + 1).is_some_and(|next| depth(next) > depth(&rows[row]));
        let spot = match result {
            Some(key) if part < BESIDE => Spot::Before(key.file),
            Some(key) if part > 1.0 - BESIDE && !has => Spot::After(key.file),
            _ => Spot::Into(of),
        };
        app.can_place(carried.id, spot).then_some((spot, row, rect))
    });
    carried.spot = aim.map(|(spot, ..)| spot);
    let t = carbon::of(ui);
    if let Some((spot, row, rect)) = aim {
        let p = ui.painter().with_clip_rect(list);
        let left = rect.left() + rows[row].left_of_results() - INDENT;
        let line = Stroke::new(2.0, t.interactive);
        match spot {
            Spot::Into(_) => {
                paint_target(&p, t, rect);
            }
            Spot::Before(_) => _ = p.hline(left..=rect.right(), rect.top(), line),
            Spot::After(_) => _ = p.hline(left..=rect.right(), rect.bottom(), line),
        }
    }
    if let Some(p) = pointer {
        if let Some(label) = &carried.label {
            let id = egui::Id::unique("tree drag");
            let layer = egui::LayerId::new(egui::Order::Foreground, id);
            paint_dragged(ui, &ui.ctx().layer_painter(layer), label, p);
            ui.ctx().set_cursor_icon(egui::CursorIcon::NoDrop);
        }
        // At the ends of the list it goes on.
        let by = match over.map(|p| (p.y - list.top(), list.bottom() - p.y)) {
            Some((top, _)) if top < NEAR => -SCROLLS,
            Some((_, bottom)) if bottom < NEAR => SCROLLS,
            _ => 0.0,
        };
        if by != 0.0 {
            let dt = ui.input(|i| i.stable_dt).min(0.1);
            app.tree.scroll_to = Some((offset + by * dt).max(0.0));
            ui.ctx().request_repaint();
        }
    }
    if ui.input(|i| i.pointer.any_released() || !i.pointer.any_down()) {
        if let Some(spot) = carried.spot {
            app.act(Action::PlaceResult(carried.id, spot));
        }
        return;
    }
    app.tree.carried = Some(carried);
}

/// No files yet: Carbon's empty state, with the one thing to do.
fn empty(ui: &mut Ui, app: &mut App) {
    let t = carbon::of(ui);
    ui.add_space(32.0);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(RichText::new(tr!("tree-empty")).font(carbon::semibold(carbon::BODY)));
        ui.label(RichText::new(tr!("tree-empty.hint")).color(t.text_secondary));
        ui.add_space(8.0);
        if ui.add(Button::primary(tr!("tree-open-files")).icon(Icon::FolderOpen)).clicked() {
            app.act(Action::OpenDialog);
        }
    });
}

/// What Select All would plot now: what the search and options show, less what is plotted.
pub fn select_all(app: &App) -> Vec<SeriesKey> {
    let plotted: std::collections::HashSet<SeriesKey> = app.plotted_here().into_iter().collect();
    app.tree.selectable.iter().copied().filter(|k| !plotted.contains(k)).collect()
}

/// Visible series in the order of the list.
fn visible_series(app: &App) -> Vec<SeriesKey> {
    app.tree.listed.clone()
}

/// Click, Ctrl and Shift choose channels; the last one is the focus.
fn choose_series(app: &mut App, key: SeriesKey, modifiers: egui::Modifiers) {
    let visible = visible_series(app);
    let add = modifiers.ctrl || modifiers.command;
    if modifiers.shift {
        let anchor = app.tree.anchor.or(match app.selection {
            Selection::Series(k) => Some(k),
            _ => None,
        });
        if let (Some(a), Some(b)) = (
            visible.iter().position(|k| Some(*k) == anchor),
            visible.iter().position(|k| *k == key),
        ) {
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            if !add {
                app.tree.chosen.clear();
            }
            app.tree.chosen.extend(visible[lo..=hi].iter().copied());
        } else {
            app.tree.chosen.clear();
            app.tree.chosen.insert(key);
            app.tree.anchor = Some(key);
        }
    } else if add {
        if !app.tree.chosen.remove(&key) {
            app.tree.chosen.insert(key);
        }
        app.tree.anchor = Some(key);
    } else {
        app.tree.chosen.clear();
        app.tree.chosen.insert(key);
        app.tree.anchor = Some(key);
    }
    app.tree.marked_group = None;
    app.act(Action::Select(Selection::Series(key)));
}

/// The series a drag of `key` carries: the visible selection when `key` is in it, else `key`.
pub(crate) fn dragged_keys(app: &App, key: SeriesKey) -> Vec<SeriesKey> {
    if app.tree.chosen.contains(&key) && app.tree.chosen.len() > 1 {
        visible_series(app).into_iter().filter(|k| app.tree.chosen.contains(k)).collect()
    } else {
        vec![key]
    }
}

/// Select `keys`. With Ctrl they join the selection; otherwise they replace it.
pub(crate) fn take_chosen(app: &mut App, keys: Vec<SeriesKey>, add: bool) {
    if !add {
        app.tree.chosen.clear();
    }
    app.tree.chosen.extend(keys.iter().copied());
    if let Some(last) = keys.last().copied() {
        app.act(Action::Select(Selection::Series(last)));
    }
}

/// What is chosen, in the order of the list, and then what is in groups that are closed.
fn chosen_or_focus(app: &App) -> Vec<SeriesKey> {
    if !app.tree.chosen.is_empty() {
        let mut left = app.tree.chosen.clone();
        let known = app.tree.listed.iter().chain(&app.tree.matched).copied();
        return known.filter(|key| left.remove(key)).collect();
    }
    match app.selection {
        Selection::Series(key) => vec![key],
        _ => Vec::new(),
    }
}

/// Enter: if every chosen channel is plotted, take them out; otherwise plot the missing ones.
fn toggle_chosen(app: &mut App) {
    if app.on_kpis() {
        return;
    }
    let keys = chosen_or_focus(app);
    if keys.is_empty() {
        return;
    }
    let all_plotted = keys.iter().all(|k| app.is_plotted(*k));
    if all_plotted {
        for key in keys {
            app.act(Action::Unplot(key));
        }
    } else {
        plot_all(app, keys.into_iter().filter(|k| !app.is_plotted(*k)).collect());
    }
}

/// Plot `keys`. From a node that is every channel under it, not the selection as it was.
fn plot_these(app: &mut App, keys: Vec<SeriesKey>, mode: Option<crate::layout::GroupMode>) {
    let keys: Vec<_> = keys.into_iter().filter(|k| app.fits_tab(*k)).collect();
    if keys.is_empty() {
        return;
    }
    take_chosen(app, keys.clone(), false);
    match mode {
        None => plot_all(app, keys),
        Some(mode) => plot_groups(app, vec![keys], mode),
    }
}

/// Plot each of these as a group, once it is asked where there are many series in them.
fn plot_groups(app: &mut App, groups: Vec<Vec<SeriesKey>>, mode: crate::layout::GroupMode) {
    if groups.iter().map(Vec::len).sum::<usize>() > SELECT_ALL_ASK {
        app.tree.confirm = Some(Confirm::PlotGroups(groups, mode));
    } else {
        groups.into_iter().for_each(|keys| app.act(Action::PlotGroup(keys, mode)));
    }
}

/// The same, with what has one value of `dimension` in one plot.
fn plot_these_by(app: &mut App, mut keys: Vec<SeriesKey>, dimension: Dimension) {
    keys.retain(|k| app.fits_tab(*k));
    if keys.is_empty() {
        return;
    }
    take_chosen(app, keys.clone(), false);

    let mut groups: HashMap<String, Vec<SeriesKey>> = HashMap::new();
    let mut order = Vec::new();
    for key in keys {
        let Some(value) = value_of(app, key, dimension) else { continue };
        if !groups.contains_key(&value) {
            order.push(value.clone());
        }
        groups.entry(value).or_default().push(key);
    }
    let groups = order.iter().filter_map(|value| groups.remove(value)).collect();
    plot_groups(app, groups, crate::layout::GroupMode::Same);
}

fn rgb_colour(rgb: u32) -> egui::Color32 {
    egui::Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// The file as a node of the overview is called: its alias, or else its name.
pub(super) fn overview_file_name(app: &App, id: FileId) -> Name {
    match app.aliases.of(Named::File(id)) {
        Some(alias) => Name::alias(alias),
        None => Name::plain(app.file(id).map(OpenFile::name).unwrap_or_default()),
    }
}

/// The color of a series, where they are colored by something.
fn browser_rgb(app: &App, key: SeriesKey) -> Option<u32> {
    let by = app.tree.view.arranged().color.on();
    app.info(key).filter(|_| !by.is_empty())?;
    let value = |dimension| value_of(app, key, dimension).unwrap_or_default();
    Some(COLOR_PALETTE[channels::color_index(&channels::color_key(&by, value))])
}

/// What a series is by a dimension, as the list has it.
fn value_of(app: &App, key: SeriesKey, dimension: Dimension) -> Option<String> {
    let info = app.info(key)?;
    Some(match dimension {
        Dimension::File => app.file(key.file).map(OpenFile::name).unwrap_or_default(),
        Dimension::Group => {
            let path = info.group.and_then(|group| app.tree.path_of(key.file, group));
            path.map_or(tr!("tree-no-group"), |path| &path.text).to_owned()
        }
        Dimension::Channel => info.name.clone(),
        Dimension::Unit => unit_or(&app.unit_of(key), tr!("tree-no-unit")).to_owned(),
    })
}

/// The color of a group, where it is that which they are colored by.
fn group_rgb(app: &App, dimension: Dimension, name: &str) -> Option<u32> {
    let by = app.tree.view.arranged().color.on();
    by.contains(&dimension).then(|| COLOR_PALETTE[channels::color_index(name)])
}

/// Colour behind the label, a little wider than the glyphs, so the row's selection stays visible.
fn paint_label_fill(ui: &Ui, x: f32, rect: Rect, galley: &egui::Galley, rgb: u32) {
    let pad_x = 4.0;
    let pad_y = 2.0;
    let fill = Rect::from_min_size(
        egui::pos2(x - pad_x, rect.center().y - galley.size().y / 2.0 - pad_y),
        Vec2::new(galley.size().x + pad_x * 2.0, galley.size().y + pad_y * 2.0),
    );
    ui.painter().rect_filled(fill, 2.0, rgb_colour(rgb));
}

/// Plot all series there are in the open files that are called as one of these is.
fn plot_same_name_of(app: &mut App, of: Vec<SeriesKey>) {
    if of.is_empty() {
        return;
    }
    take_chosen(app, of.clone(), false);
    let names: HashSet<String> =
        of.into_iter().filter_map(|key| app.info(key).map(|s| s.name.clone())).collect();
    if names.is_empty() {
        return;
    }
    let mut keys = Vec::new();
    for file in &app.files {
        let Some(ds) = &file.dataset else { continue };
        for s in &ds.series {
            if names.contains(&s.name) {
                keys.push(SeriesKey { file: file.id, series: s.id });
            }
        }
    }
    plot_all(app, keys);
}

/// Plot each of these, once it is asked where they are many.
fn plot_all(app: &mut App, keys: Vec<SeriesKey>) {
    if keys.len() > SELECT_ALL_ASK {
        app.tree.confirm = Some(Confirm::Plot(keys));
    } else {
        app.act(Action::PlotAll(keys));
    }
}

/// Before Select All plots many series, or a script is run on as many: whether it should.
/// Carbon's modal: its title and text, the buttons across its foot.
fn confirm_many(ui: &mut Ui, app: &mut App) {
    let (title, text, go) = match &app.tree.confirm {
        None => return,
        Some(Confirm::Plot(keys)) => (
            tr!("tree-confirm-plot", n = keys.len()),
            tr!("tree-confirm-plot.text"),
            tr!("tree-confirm-plot.go", n = keys.len()),
        ),
        Some(Confirm::PlotGroups(groups, _)) => {
            let n = groups.iter().map(Vec::len).sum::<usize>();
            (
                tr!("tree-confirm-plot", n = n),
                tr!("tree-confirm-plot.text-groups"),
                tr!("tree-confirm-plot.go", n = n),
            )
        }
        Some(Confirm::Add(orders)) => (
            tr!("tree-confirm-add", n = orders.len()),
            tr!("tree-confirm-add.text"),
            tr!("tree-confirm-add.go", n = orders.len()),
        ),
    };
    let mut answer = None;
    let width = 400.0;
    let modal = carbon::modal(ui.ctx(), "select all", width, |ui| {
        carbon::modal_body(ui, &title, |ui| {
            ui.label(text);
            ui.add_space(8.0);
        });
        let [cancel, plot] = carbon::modal_buttons(ui, width, tr!("common-cancel"), &go);
        if cancel.clicked() {
            answer = Some(false);
        }
        if plot.clicked() {
            answer = Some(true);
        }
    });
    if answer.is_some() || carbon::left(&modal) {
        match app.tree.confirm.take().filter(|_| answer == Some(true)) {
            Some(Confirm::Plot(keys)) => app.act(Action::PlotAll(keys)),
            Some(Confirm::PlotGroups(groups, mode)) => {
                groups.into_iter().for_each(|keys| app.act(Action::PlotGroup(keys, mode)));
            }
            Some(Confirm::Add(orders)) => orders.into_iter().for_each(|o| {
                app.act(Action::AddOrder(o));
            }),
            None => {}
        }
    }
}

/// The search, the panel's first line: Carbon's search field from edge to edge of the panel, and no
/// wider -- asked for more than the panel has, it widened that a little with every key typed, until
/// the plots had no room left. At its right what it looks at. Where it is, and the keys for what it
/// suggests.
fn search_field(ui: &mut Ui, app: &mut App) -> (Rect, suggest::Keys) {
    let row = ui.available_rect_before_wrap();
    let head = Rect::from_min_size(row.min, Vec2::new(row.width(), carbon::HEAD_H));
    app.tree.drawn.head = Some(head);
    let wide = head.expand2(Vec2::new(MARGIN, 0.0));
    let (field, scopes) =
        wide.split_left_right_at_x(wide.right() - browser::scopes_width(app, wide.width()));
    let mut ui_head = ui.new_child(UiBuilder::new().max_rect(field));
    let keys = suggest::field(&mut ui_head, app, carbon::HEAD_H);
    browser::scopes(ui, app, scopes);
    if std::mem::take(&mut app.tree.find_search) {
        if let Some(id) = app.tree.drawn.search {
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    // What is below it follows without a gap.
    let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.y, 0.0);
    ui.advance_cursor_after_rect(head);
    ui.spacing_mut().item_spacing.y = gap;
    (wide, keys)
}

/// Enter plots or takes out the chosen channels, unless it is for something else: what has the
/// focus, a menu or a dialog.
fn enter_plots(ui: &mut Ui, app: &mut App) {
    let taken = ui.memory(|m| m.focused().is_some() || m.top_modal_layer().is_some());
    if taken || app.tree.suggest.open || egui::Popup::is_any_open(ui.ctx()) {
        return;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        toggle_chosen(app);
    }
}

fn options(ui: &mut Ui, app: &mut App) {
    let f = &mut app.tree.filters;
    let width = ui.available_width();
    ui.spacing_mut().item_spacing.y = 4.0;
    // The physical quantity, as units.rs lists it: the six, Other and Unknown, the rest.
    let label = f.quantity.map_or(tr!("tree-any-quantity"), QuantityFilter::label).to_owned();
    ui.label(carbon::key(ui, tr!("tree-quantity")));
    carbon::Dropdown::new("quantity filter", label).width(width).height(32.0).show(ui, |ui| {
        carbon::option(ui, &mut f.quantity, None, tr!("tree-any-quantity"));
        let any = Pattern::new("", false);
        units::quantity_options(ui, &any, &mut f.quantity, true);
    });
    ui.add_space(8.0);
    carbon::checkbox(ui, &mut f.case_sensitive, tr!("tree-match-case"));
    let aliases = &mut app.settings.search_aliases;
    let by_alias = carbon::checkbox(ui, aliases, tr!("tree-search-aliases"));
    app.tree.drawn.by_alias = Some(by_alias.rect);
    by_alias.hint(tr!("tree-search-aliases.hint"));
    carbon::checkbox(ui, &mut f.only_plotted, tr!("tree-only-plotted"));
    carbon::checkbox(ui, &mut f.only_unclear, tr!("tree-only-unclear"));
    carbon::checkbox(ui, &mut f.hide_unplottable, tr!("tree-hide-text"));
    carbon::checkbox(ui, &mut f.hide_empty, tr!("tree-hide-empty"));
    let mut groups = !f.flat;
    carbon::checkbox(ui, &mut groups, tr!("tree-show-groups"));
    f.flat = !groups;
    ui.add_space(8.0);
    ui.label(carbon::key(ui, tr!("tree-color"))).hint(tr!("tree-color.hint"));
    let (view, drawn) = (&mut app.tree.view, &mut app.tree.drawn.arrange);
    arrange::levels(ui, arrange::Which::Color, &mut view.by.color, view.has_groups, drawn);
    ui.add_space(8.0);
    ui.label(carbon::key(ui, tr!("tree-label"))).hint(tr!("tree-label.hint"));
    arrange::levels(ui, arrange::Which::Label, &mut view.by.label, view.has_groups, drawn);
    ui.add_space(4.0);
    let reset = Button::ghost(tr!("tree-reset")).size(Size::Xs);
    let (color, label) = (app.settings.left_panel.by.color, app.settings.left_panel.by.label);
    let changed =
        *f != Filters::default() || !*aliases || (view.by.color, view.by.label) != (color, label);
    if ui.add_enabled(changed, reset).clicked() {
        (*f, *aliases) = (Filters::default(), true);
        (view.by.color, view.by.label) = (color, label);
    }
}

/// A row's ground: Carbon's tree node -- `layer-hover` under the pointer, `layer-selected`
/// and a bar of `interactive` at its left when it is the one selected.
fn row_background(ui: &Ui, rect: Rect, selected: bool, hovered: bool) {
    let t = carbon::of(ui);
    let p = ui.painter();
    if selected {
        let fill = if hovered { t.layer_selected_hover_01 } else { t.layer_selected_01 };
        p.rect_filled(rect, 0.0, fill);
        p.rect_filled(
            Rect::from_min_size(rect.min, Vec2::new(MARK_W, rect.height())),
            0.0,
            t.interactive,
        );
    } else if hovered {
        p.rect_filled(rect, 0.0, t.layer_hover_01);
    }
}

/// The caret of a node that opens; whether it was clicked.
fn arrow(ui: &mut Ui, rect: Rect, open: bool, id: egui::Id) -> bool {
    let t = carbon::of(ui);
    let response = ui.interact(rect, id, Sense::click());
    let colour = if response.hovered() { t.icon_primary } else { t.icon_secondary };
    let icon = if open { Icon::CaretDown } else { Icon::CaretRight };
    carbon::paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
        icon,
        colour,
    );
    response.clicked()
}

/// Where the caret before `icon` is clicked, as tall as its row.
fn arrow_rect(icon: Rect, row: Rect) -> Rect {
    let left = icon.left() - CARET - 4.0;
    Rect::from_min_size(egui::pos2(left, row.top()), Vec2::new(24.0, row.height()))
}

/// A text cut in the middle to fit `room`.
fn fitted(ui: &Ui, text: &str, font: &egui::FontId, room: f32) -> String {
    ui.fonts_mut(|f| {
        text::ellipsize_middle(text, room, |s| {
            f.layout_no_wrap(s.to_owned(), font.clone(), egui::Color32::WHITE).size().x
        })
    })
}

/// The warning beside what has a time that was guessed, at `right`; where it begins.
fn warning(ui: &Ui, rect: Rect, right: f32) -> Rect {
    let r = Rect::from_center_size(egui::pos2(right - 8.0, rect.center().y), Vec2::splat(16.0));
    carbon::paint_warning(ui.painter(), r, carbon::of(ui));
    r
}

/// What egui knows the row of something by, wherever in the list it is.
pub fn row_id(of: MadeOf) -> egui::Id {
    egui::Id::unique(("tree row", of))
}

/// Opens the groups that are new in the tree and show little enough, each once: what the user
/// closes stays closed.
struct AutoOpen<'a> {
    files: &'a [OpenFile],
    searching: bool,
    matches: usize,
    open: &'a mut HashSet<GroupKey>,
    seen: &'a mut HashSet<GroupKey>,
}

impl AutoOpen<'_> {
    fn groups(&mut self, branch: &Branch, above: bool) {
        for group in branch.groups() {
            let file = group.file.and_then(|id| self.files.iter().find(|f| f.id == id));
            if file.is_some_and(|f| f.dataset.is_none()) {
                // Nobody knows yet how much there is in it.
                continue;
            }
            if !self.seen.contains(&group.id) {
                let n = group.count;
                let total = file.and_then(|f| f.dataset.as_ref()).map_or(0, |d| d.series.len());
                let few = match self.searching {
                    true => self.matches > 0 && self.matches < AUTO_OPEN_BELOW,
                    false => total <= AUTO_OPEN_BELOW && n <= AUTO_OPEN_BELOW,
                };
                if above && few {
                    self.open.insert(group.id);
                }
                if n > 0 {
                    self.seen.insert(group.id);
                }
            }
            let open = self.open.contains(&group.id);
            self.groups(&group.below, open);
        }
    }
}

/// A group of the channel browser that is no file at the top.
#[allow(clippy::too_many_arguments)]
fn dim_row(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    (response, twice): (&egui::Response, bool),
    (dimension, file, id): (Dimension, Option<FileId>, GroupKey),
    (name, path, own): (&str, Option<&str>, Option<(FileId, GroupId)>),
    (depth, shown, open): (usize, usize, bool),
) {
    let t = carbon::of(ui);
    app.tree.drawn.dims.push((id, rect));
    let selected = app.tree.marked_group == Some(id);
    row_background(ui, rect, selected, response.hovered());
    let badge = icon_rect(rect, depth);
    let arrow_rect = arrow_rect(badge, rect);
    if arrow(ui, arrow_rect, open, ui.scope_id().with(("dim arrow", id))) {
        app.tree.open_group(id, !open);
        return;
    }
    // What it is of, which its name alone does not always say.
    let icon = arrange::icon(dimension);
    carbon::paint_icon(ui.painter(), badge, icon, arrange::tag(dimension, t).icon);
    let right = count_of(ui, rect, shown);
    if dimension == Dimension::File {
        if let Some(file_id) = file {
            let h = rect.height();
            let close_rect = rect.with_min_x(rect.right() - h);
            app.tree.drawn.closes.push((file_id, close_rect));
            if rect.width() > h * 3.0 {
                let close = chrome::close_button(
                    ui,
                    close_rect,
                    ui.scope_id().with(("close nested", id)),
                    tr!("tree-close"),
                );
                if close.clicked() {
                    app.act(Action::CloseFile(file_id));
                    return;
                }
            }
        }
    }
    let x = after(badge);
    let font = carbon::semibold(carbon::BODY);
    let room = (right - x - 8.0).max(10.0);
    let colour = group_rgb(app, dimension, path.unwrap_or(name));
    let ink = colour.map(|rgb| rgb_colour(channels::ink_on(rgb))).unwrap_or(t.text_primary);
    let galley = if dimension == Dimension::File {
        if let Some(file) = file {
            let job = overview_file_name(app, file).fitted(ui.ctx(), &font, room).job(&font, ink);
            ui.fonts_mut(|f| f.layout_job(job))
        } else {
            let shown = fitted(ui, name, &font, room);
            ui.painter().layout_no_wrap(shown, font, ink)
        }
    } else {
        let shown = fitted(ui, name, &font, room);
        ui.painter().layout_no_wrap(shown, font, ink)
    };
    if let Some(rgb) = colour {
        paint_label_fill(ui, x, rect, &galley, rgb);
    }
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    if twice {
        app.tree.open_group(id, !open);
    } else if response.clicked() {
        app.tree.marked_group = Some(id);
        // What there is to know of it is beside the plots, where it is of one file.
        let selected = file.map(Selection::File);
        let own = own.map(|(file, group)| Selection::Group(file, group));
        if let Some(selected) = selected.or(own) {
            app.act(Action::Select(selected));
        }
    }
    dim_menu(app, response, id, file);
}

fn dim_menu(app: &mut App, response: &egui::Response, id: GroupKey, file: Option<FileId>) {
    let menu = carbon::context_menu(response);
    menu.id(response.id.with("menu")).show(|ui| {
        match expand_items(ui, app) {
            Some(Fold::Open) => app.tree.open_group(id, true),
            Some(Fold::Close) => app.tree.open_group(id, false),
            Some(Fold::OpenAll) => open_all_in(app, id),
            None => {}
        }
        clear_filters_item(ui, app);
        let item = carbon::menu_item(ui, tr!("tree-select-visible"));
        app.tree.drawn.menu.push((tr!("tree-select-visible").to_owned(), item.rect));
        if item.hint(tr!("tree-select-visible.hint")).clicked() {
            let keys = channels_under(app, id);
            take_chosen(app, keys, ui.input(|i| i.modifiers.ctrl || i.modifiers.command));
            ui.close();
        }
        plot_items(ui, app, |app| channels_under(app, id));
        if let Some(file) = file {
            alias_items(ui, app, Named::File(file));
        }
    });
}

/// What takes all filters off, where there are any.
fn clear_filters_item(ui: &mut Ui, app: &mut App) {
    if app.tree.view.filter.is_empty() {
        return;
    }
    let item = carbon::menu_item(ui, tr!("tree-filter-reset"));
    app.tree.drawn.menu.push((tr!("tree-filter-reset").to_owned(), item.rect));
    if item.clicked() {
        app.tree.view.filter.clear();
        ui.close();
    }
}

/// What is done to a group in its menu.
enum Fold {
    Open,
    Close,
    /// With all groups in it.
    OpenAll,
}

fn expand_items(ui: &mut Ui, app: &mut App) -> Option<Fold> {
    let mut picked = None;
    for (text, fold) in [
        (tr!("tree-expand"), Fold::Open),
        (tr!("tree-collapse"), Fold::Close),
        (tr!("tree-expand-all"), Fold::OpenAll),
    ] {
        let item = carbon::menu_item(ui, text);
        app.tree.drawn.menu.push((text.to_owned(), item.rect));
        if item.clicked() {
            picked = Some(fold);
            ui.close();
        }
    }
    picked
}

/// Open a group and all in it, those too that a file has itself.
fn open_all_in(app: &mut App, id: GroupKey) {
    let Some(group) = app.tree.branch.find(id) else { return };
    let (mut ids, file) = (HashSet::from([id]), group.file);
    group.below.ids(&mut ids);
    for id in ids {
        app.tree.open_group(id, true);
    }
    for group in file.map(|file| own_groups_of(app, file)).unwrap_or_default() {
        app.tree.set_open(group, true);
    }
}

/// The groups that a file has itself.
fn own_groups_of(app: &App, file: FileId) -> Vec<Node> {
    let groups = app.dataset(file).map(|ds| ds.groups.iter().map(|g| Node::Group(file, g.id)));
    groups.into_iter().flatten().collect()
}

/// Open or close every group there is.
fn fold_every(app: &mut App, open: bool) {
    let mut ids = HashSet::new();
    app.tree.branch.ids(&mut ids);
    for id in ids {
        app.tree.open_group(id, open);
    }
    let files: Vec<FileId> = app.files.iter().map(|file| file.id).collect();
    for file in files {
        for group in own_groups_of(app, file) {
            app.tree.set_open(group, open);
        }
    }
}

/// Close every group, so that only the first level of the tree remains.
pub(super) fn collapse_all(app: &mut App) {
    fold_every(app, false);
}

pub(super) fn expand_all(app: &mut App) {
    fold_every(app, true);
}

/// Whether a series is one to look at: it can be plotted, and is not the time of others.
fn is_channel(app: &App, key: SeriesKey) -> bool {
    app.info(key).is_some_and(|s| s.dtype.is_plottable() && !s.is_master)
}

/// What Select All and Plot take of the group `id`: the channels in it, in the order of the tree.
fn channels_under(app: &App, id: GroupKey) -> Vec<SeriesKey> {
    let keys = app.tree.branch.find(id).map(|group| group.below.keys()).unwrap_or_default();
    keys.into_iter().filter(|key| is_channel(app, *key)).collect()
}

/// Open a group that a file has itself, and all in it.
fn expand_mdf_group(app: &mut App, file: FileId, group: GroupId) {
    let Some(ds) = app.dataset(file).cloned() else { return };
    let up = |of: &GroupId| ds.group(*of).and_then(|g| g.parent);
    let within = |of: GroupId| {
        std::iter::successors(Some(of), up).take(ds.groups.len()).any(|above| above == group)
    };
    for inner in ds.groups.iter().filter(|g| within(g.id)) {
        app.tree.set_open(Node::Group(file, inner.id), true);
    }
}

/// Draw one of the rows. It may have been clicked `twice` though it was not under the pointer any
/// more: see [`Adds::twice`].
fn draw_row(ui: &mut Ui, app: &mut App, row: &Row, rect: Rect, twice: bool) {
    let id = match row {
        Row::Dim { id, .. } => egui::Id::unique(("tree dim", id)),
        _ => match row.of() {
            Some(of) => row_id(of),
            None => ui.next_auto_id(),
        },
    };
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let twice = twice || response.double_clicked();
    match row {
        Row::File { file, shown, total, open } => {
            file_row(ui, app, rect, (&response, twice), *file, *shown, *total, *open)
        }
        Row::Group { file, group, depth, shown, open } => {
            group_row(ui, app, rect, (&response, twice), *file, *group, *depth, *shown, *open)
        }
        Row::Series { key, depth, label } => {
            series_row(ui, app, rect, (&response, twice), *key, *depth, *label)
        }
        Row::Dim { dimension, name, path, own, depth, shown, open, file, id } => {
            let (of, called) = ((*dimension, *file, *id), (name.as_str(), path.as_deref(), *own));
            dim_row(ui, app, rect, (&response, twice), of, called, (*depth, *shown, *open))
        }
        Row::Empty { searching } => {
            let text = if *searching { tr!("tree-nothing-found") } else { tr!("tree-file-empty") };
            // In a narrow panel on more than one line: nothing is listed under it then.
            let (x, ink) = (after(icon_rect(rect, 0)), carbon::of(ui).text_helper);
            let font = carbon::sans(carbon::LABEL);
            let galley = ui.painter().layout(text.to_owned(), font, ink, rect.right() - x);
            let line = galley.rows.first().map_or(galley.size().y, |row| row.rect().height());
            ui.painter().galley(egui::pos2(x, rect.center().y - line / 2.0), galley, ink);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn file_row(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    (response, twice): (&egui::Response, bool),
    id: FileId,
    shown: usize,
    total: usize,
    open: bool,
) {
    file_row_as(ui, app, rect, (response, twice), id, shown, total, open, false);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn file_row_as(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    (response, twice): (&egui::Response, bool),
    id: FileId,
    shown: usize,
    total: usize,
    open: bool,
    compact: bool,
) {
    let badge_rect = match compact {
        // Nothing opens there: no caret is before it.
        true => icon_rect(rect.translate(Vec2::new(MARGIN - indent(0), 0.0)), 0),
        false => icon_rect(rect, 0),
    };
    let close_rect = rect.with_min_x(rect.right() - rect.height());
    app.tree.drawn.files.push((id, badge_rect));
    app.tree.drawn.closes.push((id, close_rect));
    let Some(file) = app.file(id) else { return };
    let t = carbon::of(ui);
    let selected = app.selection == Selection::File(id);
    let lit = response.hovered() || app.tree.lit == Some(MadeOf::File(id));
    row_background(ui, rect, selected, lit);
    let h = rect.height();
    let arrow_rect = arrow_rect(badge_rect, rect);
    let x = after(badge_rect);

    // Right side, from the right edge in.
    let mut right = rect.right();
    right -= h + 4.0;
    let (tail, tail_colour) = match &file.status {
        Status::Opening => {
            let tail = match file.progress.found() {
                0 => tr!("tree-opening").to_owned(),
                found => tr!("tree-found", found = found),
            };
            (tail, t.text_secondary)
        }
        Status::Loading => (tr!("tree-reading").to_owned(), t.text_secondary),
        Status::Failed(_) => (tr!("tree-failed").to_owned(), t.text_error),
        Status::Ready if app.tree.searching() && !compact => {
            (format!("{shown}/{total}"), t.text_secondary)
        }
        Status::Ready => (total.to_string(), t.text_secondary),
    };
    let job = carbon::numbers_in(&tail, carbon::LABEL, tail_colour);
    let tail_galley = ui.fonts_mut(|f| f.layout_job(job));
    right -= tail_galley.size().x;
    ui.painter().galley(
        egui::pos2(right, rect.center().y - tail_galley.size().y / 2.0),
        tail_galley,
        tail_colour,
    );
    right -= 8.0;
    let unclear = file.unclear;
    if unclear > 0 {
        let r = warning(ui, rect, right);
        ui.interact(r, ui.scope_id().with(("file warn", id)), Sense::hover())
            .hint(tr!("tree-unclear", unclear = unclear));
        right = r.left() - 8.0;
    }

    // Where a DBC can decode the file's CAN frames: its tag, at the end of the name.
    let dbc = file.has_can.then(|| {
        let galley = ui.painter().layout_no_wrap(
            "DBC".to_owned(),
            carbon::sans(carbon::LABEL),
            t.text_primary,
        );
        let w = galley.size().x + 16.0;
        let r = Rect::from_center_size(
            egui::pos2(right - w / 2.0, rect.center().y),
            Vec2::new(w, 18.0),
        );
        right -= w + 8.0;
        r
    });

    // The name, cut in the middle to fit what is left. The file bar keeps alias and name;
    // a node of the overview is called by the alias alone.
    let name = if compact { app.name_of(file) } else { overview_file_name(app, id) };
    let room = (right - x).max(10.0);
    let font = carbon::semibold(carbon::BODY);
    // While searching, a file with nothing found steps back.
    let colour = (!compact).then(|| group_rgb(app, Dimension::File, &file.name())).flatten();
    let ink = match shown == 0 && app.tree.searching() {
        true => t.text_disabled,
        false if app.on_kpis() && app.has_kpis(MadeOf::File(id)) => ScriptKind::Kpi.colour(t),
        false => colour.map(|rgb| rgb_colour(channels::ink_on(rgb))).unwrap_or(t.text_primary),
    };
    let job = name.fitted(ui.ctx(), &font, room).job(&font, ink);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    if let Some(rgb) = colour {
        paint_label_fill(ui, x, rect, &galley, rgb);
    }
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);

    let kind = file.format();
    let version = file.dataset.as_ref().and_then(|d| d.origin.format_version.clone());
    if file.status == Status::Opening {
        carbon::spinner(ui, 16.0).paint_at(ui, badge_rect.shrink(2.0));
    } else {
        chrome::paint_badge(ui, badge_rect, kind);
    }
    let (_, format_name) = chrome::badge(kind);
    let tooltip = {
        let mut t = format!("{}\n{}", file.path.display(), format_name);
        if let Some(v) = &version {
            t.push(' ');
            t.push_str(v);
        }
        if let Status::Failed(e) = &file.status {
            t.push_str("\n\n");
            t.push_str(&tr!("tree-not-opened", error = e));
        }
        t
    };
    let has_children = file.dataset.is_some();

    // The close button.
    let close =
        chrome::close_button(ui, close_rect, ui.scope_id().with(("close", id)), tr!("tree-close"));
    if close.clicked() {
        app.act(Action::CloseFile(id));
        return;
    }
    if let Some(r) = dbc {
        if dbc_button(ui, file, r).clicked() {
            app.act(Action::DbcDialog(id));
            return;
        }
    }
    let folds = !compact && has_children;
    if folds && arrow(ui, arrow_rect, open, ui.scope_id().with(("file arrow", id))) {
        app.tree.toggle(Node::File(id), open);
        return;
    }
    if folds && twice {
        app.tree.toggle(Node::File(id), open);
    } else if response.clicked() {
        app.tree.marked_group = None;
        app.act(Action::Select(Selection::File(id)));
    }
    row_menu(app, response, MadeOf::File(id), false, folds);
    response.clone().hint(tooltip);
}

/// The DBC button of a file with CAN frames: a gray tag, green once a DBC decodes them; a
/// click asks for a DBC file to decode them with.
fn dbc_button(ui: &mut Ui, file: &OpenFile, rect: Rect) -> egui::Response {
    let t = carbon::of(ui);
    let busy = file.dbc_busy;
    let sense = if busy { Sense::hover() } else { Sense::click() };
    let response = ui.interact(rect, ui.scope_id().with(("dbc", file.id)), sense);
    let loaded = !file.dbcs.is_empty();
    let tag = if loaded { t.tag_green } else { t.tag_gray };
    let fill = if response.hovered() && !busy { tag.hover } else { tag.background };
    carbon::paint_tag(ui.painter(), rect, fill);
    let text = if busy { "…" } else { "DBC" };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        carbon::sans(carbon::LABEL),
        tag.text,
    );
    if response.has_focus() {
        ui.painter().rect_stroke(rect, 9.0, Stroke::new(1.0, t.focus), egui::StrokeKind::Outside);
    }
    let mut hint = if loaded {
        let names: Vec<&str> = file.dbcs.iter().map(|d| d.name.as_str()).collect();
        tr!("tree-decoded", files = names.join(", "))
    } else {
        tr!("tree-has-can").to_owned()
    };
    if busy {
        hint = tr!("tree-decoding").to_owned();
    } else if !loaded && !file.embedded_dbcs.is_empty() {
        hint.push('\n');
        hint.push_str(&tr!("tree-dbc-attached", n = file.embedded_dbcs.len()));
    }
    response.hint(hint)
}

#[allow(clippy::too_many_arguments)]
fn group_row(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    (response, twice): (&egui::Response, bool),
    file: FileId,
    group: GroupId,
    depth: usize,
    shown: usize,
    open: bool,
) {
    let Some(ds) = app.dataset(file).cloned() else { return };
    let Some(g) = ds.group(group) else { return };
    let t = carbon::of(ui);
    let selected = app.selection == Selection::Group(file, group);
    let lit = response.hovered() || app.tree.lit == Some(MadeOf::Group(file, group));
    row_background(ui, rect, selected, lit);
    let icon_rect = icon_rect(rect, depth);
    let arrow_rect = arrow_rect(icon_rect, rect);
    let hue = arrange::tag(Dimension::Group, t).icon;
    carbon::paint_icon(ui.painter(), icon_rect, group_icon(g.kind), hue);
    app.tree.drawn.groups.push((file, group, icon_rect));
    let x = after(icon_rect);
    let right = count_of(ui, rect, shown);
    let room = (right - x - 8.0).max(10.0);
    // One with KPIs in the tables stands out where those are.
    let of = MadeOf::Group(file, group);
    let has_kpis = app.on_kpis() && app.has_kpis(of);
    let colour = app.tree.path_of(file, group).map(|path| path.text.as_str());
    let colour = colour.and_then(|path| group_rgb(app, Dimension::Group, path));
    let ink = colour.map_or(t.text_primary, |rgb| rgb_colour(channels::ink_on(rgb)));
    let (font, ink) = name_look(t, has_kpis, ink);
    let name = fitted(ui, &g.name, &font, room);
    let galley = ui.painter().layout_no_wrap(name, font, ink);
    if let Some(rgb) = colour {
        paint_label_fill(ui, x, rect, &galley, rgb);
    }
    let at = egui::pos2(x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
    if has_kpis {
        let h = rect.height();
        remove_kpis_button(ui, app, rect.with_min_x(rect.right() - h), of);
    }
    if arrow(ui, arrow_rect, open, ui.scope_id().with(("group arrow", file, group.0))) {
        app.tree.toggle(Node::Group(file, group), open);
        return;
    }
    if twice {
        app.tree.toggle(Node::Group(file, group), open);
    } else if response.clicked() {
        app.tree.marked_group = None;
        app.act(Action::Select(Selection::Group(file, group)));
    }
    row_menu(app, response, of, false, true);
    if let Some(c) = &g.comment {
        response.clone().hint(c);
    }
}

fn group_icon(kind: GroupKind) -> Icon {
    match kind {
        GroupKind::Bus => Icon::ArrowsHorizontal,
        GroupKind::Message => Icon::Email,
        GroupKind::Channels | GroupKind::Folder => arrange::icon(Dimension::Group),
    }
}

/// How many series there are under a row, at the right of it; where that begins.
fn count_of(ui: &Ui, rect: Rect, n: usize) -> f32 {
    let (font, ink) = (carbon::mono(carbon::LABEL), carbon::of(ui).text_secondary);
    let count = ui.painter().layout_no_wrap(n.to_string(), font, ink);
    let right = rect.right() - 28.0 - count.size().x;
    let at = egui::pos2(right, rect.center().y - count.size().y / 2.0);
    ui.painter().galley(at, count, ink);
    right
}

/// How the name of a series or a group is set: in the KPIs tab one that has some is in their colour,
/// and heavier than the others, as not everyone sees that.
fn name_look(
    t: &carbon::Tokens,
    has_kpis: bool,
    ink: egui::Color32,
) -> (egui::FontId, egui::Color32) {
    match has_kpis {
        true => (carbon::semibold(carbon::BODY), ScriptKind::Kpi.colour(t)),
        false => (carbon::sans(carbon::BODY), ink),
    }
}

/// The × of a series or a group that has KPIs in the tables.
fn remove_kpis_button(ui: &mut Ui, app: &mut App, rect: Rect, of: MadeOf) {
    app.tree.drawn.kpis.push((of, rect));
    let id = egui::Id::unique(("remove kpis", of));
    if chrome::close_button(ui, rect, id, tr!("tree-remove-kpis-row")).clicked() {
        app.act(Action::RemoveKpis(of));
    }
}

/// The dot of a series at `at`: in its colour while it is `drawn`, and faint while it is not. None has an
/// edge, as in the legends.
fn series_dot(ui: &Ui, at: egui::Pos2, swatch: Option<Swatch>, drawn: bool) {
    const R: f32 = 4.5;
    let (t, p) = (carbon::of(ui), ui.painter());
    match swatch {
        Some(swatch) => swatch.dot(p, at, R),
        // It has no colour of its own.
        None if drawn => _ = p.circle_filled(at, R, t.icon_secondary),
        None => _ = p.circle_filled(at, R, t.border_subtle_01),
    }
}

/// The row of a series in the `folders` it would be in, to show how the list is arranged: nothing of it
/// can be clicked.
pub(crate) fn sample(ui: &mut Ui, folders: &[(Dimension, &str)], series: LayoutJob) {
    let t = carbon::of(ui);
    let rows = folders.len() + 1;
    let size = Vec2::new(ui.available_width(), rows as f32 * ROW_H + 2.0 * MARGIN);
    let (ground, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter().with_clip_rect(ground.intersect(ui.clip_rect()));
    p.rect_filled(ground, 0.0, t.background);
    let row = |i: usize| {
        let top = ground.top() + MARGIN + i as f32 * ROW_H;
        Rect::from_min_size(egui::pos2(ground.left(), top), Vec2::new(size.x, ROW_H))
    };
    for (i, (dimension, name)) in folders.iter().enumerate() {
        let icon = icon_rect(row(i), i);
        let caret = Rect::from_center_size(arrow_rect(icon, row(i)).center(), Vec2::splat(16.0));
        carbon::paint_icon(&p, caret, Icon::CaretDown, t.icon_secondary);
        carbon::paint_icon(&p, icon, arrange::icon(*dimension), arrange::tag(*dimension, t).icon);
        let name =
            p.layout_no_wrap((*name).to_owned(), carbon::semibold(carbon::BODY), t.text_primary);
        let y = row(i).center().y - name.size().y / 2.0;
        p.galley(egui::pos2(after(icon), y), name, t.text_primary);
    }
    let (at, galley) = (icon_rect(row(rows - 1), rows - 1), p.layout_job(series));
    series_dot(ui, at.center(), None, false);
    let y = at.center().y - galley.size().y / 2.0;
    p.galley(egui::pos2(after(at), y), galley, t.text_primary);
}

/// How wide each of some parts of a row may be that need as much as in `wide`, for all to be in `room`:
/// what needs less than its share has all it needs. The one at `first` has half of the room before the
/// others share the rest.
fn shares(wide: &[f32], room: f32, first: Option<usize>) -> Vec<f32> {
    let share = |of: &[usize], room: f32, out: &mut Vec<f32>| {
        let mut of = of.to_vec();
        of.sort_by(|a, b| wide[*a].total_cmp(&wide[*b]));
        let (mut left, mut others) = (room.max(0.0), of.len());
        for i in of {
            out[i] = wide[i].min(left / others as f32);
            (left, others) = (left - out[i], others - 1);
        }
    };
    let mut out = vec![0.0; wide.len()];
    let all: Vec<usize> = (0..wide.len()).collect();
    share(&all, room, &mut out);
    if let Some(first) = first.filter(|i| out[*i] < wide[*i].min(room / 2.0)) {
        out[first] = wide[first].min(room / 2.0);
        let (others, left) = (all.into_iter().filter(|i| *i != first), room - out[first]);
        share(&others.collect::<Vec<_>>(), left, &mut out);
    }
    out
}

/// One of the parts of what a row says of a series.
struct Said {
    what: Dimension,
    name: Name,
    /// Where the search found something in it.
    hits: Vec<Range<usize>>,
    font: egui::FontId,
}

impl Said {
    /// What is between this and the one after it: a dot, but for a unit, which is smaller.
    fn apart(&self, next: &Said) -> Option<&'static str> {
        let unit = [self, next].iter().any(|said| said.what == Dimension::Unit);
        (!unit).then_some(" · ")
    }
}

/// Cut them to what of `room` each can have. Where that is next to nothing for one, the last of those is
/// left out: what there is under the pointer says all.
fn cut_to_fit(ui: &Ui, parts: &mut Vec<Said>, room: f32) {
    const LEAST: f32 = 32.0;
    let wide = |said: &Said| said.name.width(ui.ctx(), &said.font).ceil();
    loop {
        let between: f32 = parts
            .windows(2)
            .map(|two| match two[0].apart(&two[1]) {
                Some(dot) => Name::plain(dot).width(ui.ctx(), &carbon::sans(carbon::BODY)).ceil(),
                None => UNIT_GAP,
            })
            .sum();
        let all: Vec<f32> = parts.iter().map(wide).collect();
        let first = parts.iter().position(|said| said.what == Dimension::Channel);
        let shares = shares(&all, room - between, first);
        let too_little = |i: &usize| Some(*i) != first && shares[*i] < all[*i].min(LEAST);
        if let Some(out) = (0..parts.len()).rev().find(too_little).filter(|_| parts.len() > 1) {
            parts.remove(out);
            continue;
        }
        for (said, share) in parts.iter_mut().zip(shares) {
            let fitted = said.name.fitted_marked(ui.ctx(), &said.hits, &said.font, share.max(10.0));
            (said.name, said.hits) = fitted;
        }
        return;
    }
}

/// Put `more` after what is in `job`, `gap` from it.
fn and_then(job: &mut LayoutJob, more: &LayoutJob, gap: f32) {
    for (i, section) in more.sections.iter().enumerate() {
        let gap = if i == 0 { gap } else { section.leading_space };
        let of_it = section.byte_range.start.0..section.byte_range.end.0;
        job.append(&more.text[of_it], gap, section.format.clone());
    }
}

#[allow(clippy::too_many_arguments)]
fn series_row(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    (response, twice): (&egui::Response, bool),
    key: SeriesKey,
    depth: usize,
    label: Label,
) {
    let Some(ds) = app.dataset(key.file).cloned() else { return };
    let Some(s) = ds.series(key.series) else { return };
    let t = carbon::of(ui);
    let kind = app.kind_of(key);
    let marks = kind == ScriptKind::Highlight;
    // In the KPIs tab no series is ticked: only KPIs are in the tables.
    let kpis = app.on_kpis();
    let has_kpis = kpis && app.has_kpis(key.into());
    let plotted = match app.result(key.file) {
        Some(d) if marks => d.shown,
        _ => app.is_plotted(key),
    };
    let numbers = s.dtype.is_plottable();
    let plottable = app.fits_tab(key) || (marks && !kpis);
    let selected = app.selection == Selection::Series(key) || app.tree.chosen.contains(&key);
    let lit = response.hovered() || app.tree.lit == Some(MadeOf::Series(key));
    row_background(ui, rect, selected, lit);
    let toggle = || match marks {
        true => Action::ShowHighlights(key.file, !plotted),
        false => Action::Toggle(key),
    };

    // One dot before its name: in the colour it is drawn in while it is, in its plot or on the map
    // alone, and faint while it is not.
    let box_rect = icon_rect(rect, depth);
    let on_map = !plotted && !app.on_a_page() && app.geo.on_map().contains(&key);
    let swatch = match (plotted, on_map) {
        (_, true) => app.map_swatch(key),
        (true, false) => app.swatch(key),
        (false, false) => None,
    };
    if !kpis {
        series_dot(ui, box_rect.center(), swatch, plotted || on_map);
    }
    if !kpis {
        let mark = ui.interact(
            box_rect.expand(4.0),
            ui.scope_id().with(("mark", key.file, key.series.0)),
            Sense::hover(),
        );
        let _ = if marks {
            mark.hint(if plotted {
                tr!("tree-highlights-hide")
            } else {
                tr!("tree-highlights-show")
            })
        } else if plottable {
            mark.hint(if plotted { tr!("tree-unplot") } else { tr!("tree-plot") })
        } else if kind == ScriptKind::Kpi {
            mark.hint(tr!("tree-kpis-elsewhere"))
        } else if numbers {
            mark.hint(tr!("tree-analysis-elsewhere"))
        } else {
            mark.hint(tr!("tree-cannot-plot", kind = s.dtype.to_string()))
        };
    }
    let colour = browser_rgb(app, key);
    let mut x = if kpis { box_rect.left() } else { after(box_rect) };

    let row = app.result(key.file).filter(|_| kpis && kind == ScriptKind::Kpi);
    if let Some(colours) = row.map(|d| app.row_colours(d)) {
        // That of its row.
        let at = egui::pos2(x + 4.0, rect.center().y);
        ui.painter().circle_filled(at, 4.0, colours[usize::from(app.dark)]);
        x += 8.0 + 8.0;
    }

    // At the right, in from the edge: for what a script made the ×, below that of its file; and its
    // settings, if it has any.
    let mut right = rect.right();
    let mut button = || {
        right -= rect.height();
        Rect::from_min_size(egui::pos2(right, rect.top()), Vec2::splat(rect.height()))
    };
    let made = app.result(key.file).map(|d| {
        let has_settings = app.post.script(&d.script).is_some_and(|s| !s.settings.is_empty());
        let has_settings = has_settings || matches!(kind, ScriptKind::Analysis | ScriptKind::Kpi);
        let failure = d.failure.clone().filter(|_| !d.busy());
        // What it waits for: Python, or another one.
        let waits = d.keeps_waiting().then(|| match app.post.doing().filter(|_| d.runs()) {
            Some(doing) if !doing.says().is_empty() => {
                tr!("tree-being-made-with", doing = doing.says())
            }
            Some(_) => tr!("tree-being-made").to_owned(),
            None => tr!("tree-waits").to_owned(),
        });
        (listed_as(d, &app.tree.elsewhere), has_settings, waits, failure)
    });
    if made.is_some() {
        post::ui::remove_button(ui, app, button(), key.file);
    } else if has_kpis {
        remove_kpis_button(ui, app, button(), key.into());
    }
    if made.as_ref().is_some_and(|(_, has_settings, ..)| *has_settings) {
        post::ui::settings_button(ui, app, button(), key.file);
    }
    right -= 4.0;

    // Before those what there is to say of it: that its time is a guess, that a script is at
    // work on it or failed.
    let tb = ds.time_base(s.time_base);
    let unclear = tb.is_some_and(|t| t.confidence.needs_attention());
    if unclear {
        right = warning(ui, rect, right).left() - 8.0;
    }
    let at = Rect::from_center_size(egui::pos2(right - 8.0, rect.center().y), Vec2::splat(16.0));
    if matches!(app.data.get(&key), Some(SeriesData::Loading)) {
        // Its samples, or those of what it is made from, are being read.
        carbon::spinner(ui, 16.0).paint_at(ui, at.shrink(2.0));
        right = at.left() - 4.0;
    } else if let Some((_, _, waits, failure)) = &made {
        if let Some(waits) = waits {
            carbon::spinner(ui, 16.0).paint_at(ui, at.shrink(2.0));
            let id = ui.scope_id().with(("made", key.file));
            ui.interact(at, id, Sense::hover()).hint(waits.as_str());
            right = at.left() - 4.0;
        } else if failure.is_some() {
            let (colour, icon, inner) = carbon::Severity::Error.look(t);
            carbon::paint_filled(ui.painter(), at, icon, colour, inner);
            right = at.left() - 4.0;
        }
    }

    // Before its name, that an AI had a part in it.
    if app.is_by_ai(key.file) {
        let at = egui::pos2(x + carbon::AI_MINI / 2.0, rect.center().y);
        let at = Rect::from_center_size(at, Vec2::splat(carbon::AI_MINI));
        let mut acts = Vec::new();
        crate::ai::label::label_of(ui, app, key, at, &mut acts);
        app.tree.drawn.ai.push((key, at));
        acts.into_iter().for_each(|act| app.act(act));
        x = at.right() + 6.0;
    }

    // The unit shown is the one in force: the file's, or the one assigned to it here. Highlights have
    // none, and neither have KPIs: how many there are stands there.
    let result = app.result(key.file).filter(|d| d.handle.is_some());
    let unit = match result {
        Some(d) if marks => d.highlights().len().to_string(),
        Some(d) if kind == ScriptKind::Kpi => d.kpis().map_or(0, |all| all.len()).to_string(),
        _ => app.unit_of(key).label().to_owned(),
    };
    let groups = app.tree.groups_of(key, s);
    let mut parts = label.said(|part| match part {
        Dimension::Channel | Dimension::File => true,
        Dimension::Group => groups.is_some(),
        Dimension::Unit => !unit.is_empty(),
    });
    // In a group of its name its alias is not said yet.
    let alias = app.aliases.of(Named::Series(key)).filter(|_| !parts.contains(&Dimension::Channel));
    let alias = alias.map(Name::alias);
    if alias.is_some() {
        parts.insert(0, Dimension::Channel);
    }
    // What a script made is called after the script here, its source being the row above, unless it was
    // put elsewhere. There it is called after that as well, and what made it is in its colour.
    let elsewhere =
        made.is_some() && !label.has(Dimension::File) && app.tree.elsewhere.contains(&key.file);
    let (name, ink) = match &made {
        Some((label, ..)) => (label.as_str(), kind.colour(t)),
        None => (s.name.as_str(), t.text_primary),
    };
    let (font, ink) = name_look(t, has_kpis, ink);
    let name = match (elsewhere, alias) {
        (true, _) => app.series_name(key).without_ai(),
        (_, Some(alias)) => alias,
        _ => Name::after(app.aliases.of(Named::Series(key)), name),
    };
    let called = |what: Dimension| {
        let (name, font) = match what {
            Dimension::Channel => (name.clone(), font.clone()),
            Dimension::File => {
                (overview_file_name(app, app.root(key.file)), carbon::sans(carbon::BODY))
            }
            Dimension::Group => {
                (Name::plain(groups.clone().unwrap_or_default()), carbon::sans(carbon::BODY))
            }
            Dimension::Unit => (Name::plain(unit.as_str()), carbon::sans(carbon::LABEL)),
        };
        // What the search found of it is marked.
        let hits = app.tree.marks(what, &name, app.settings.search_aliases);
        Said { what, name, hits, font }
    };
    let mut parts: Vec<Said> = parts.into_iter().map(called).collect();
    let found = parts.iter().any(|said| said.what != Dimension::Unit && !said.hits.is_empty());
    if found {
        app.tree.drawn.marked.push(key);
    }
    let text_colour = match colour {
        Some(rgb) => rgb_colour(channels::ink_on(rgb)),
        None if numbers => ink,
        None => t.text_disabled,
    };
    app.post.last.names.push((key, egui::pos2(x, rect.center().y), text_colour));
    cut_to_fit(ui, &mut parts, (right - x).max(10.0));
    let mark = |found: &mut TextFormat| (found.color, found.background) = (ink, t.highlight);
    let mut job = LayoutJob::default();
    for (i, said) in parts.iter().enumerate() {
        // What it is called first stands out from what else there is to say.
        let ink = match colour {
            None if i > 0 && numbers => t.text_secondary,
            _ => text_colour,
        };
        let format = |ink| TextFormat::simple(said.font.clone(), ink);
        let of_script = said.what == Dimension::Channel && elsewhere && !has_kpis;
        let part = match of_script {
            true => said.name.marked_on(&said.hits, format(t.text_primary), t.background, mark),
            false => said.name.marked(&said.hits, format(ink), mark),
        };
        let gap = match i.checked_sub(1).map(|before| parts[before].apart(said)) {
            Some(Some(dot)) => {
                let format = TextFormat { font_id: carbon::sans(carbon::BODY), ..format(ink) };
                job.append(dot, 0.0, format);
                0.0
            }
            Some(None) => UNIT_GAP,
            None => 0.0,
        };
        and_then(&mut job, &part, gap);
    }
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    app.tree.drawn.series.push((key, box_rect, galley.text().to_owned()));
    if let Some(rgb) = colour {
        paint_label_fill(ui, x, rect, &galley, rgb);
    }
    ui.painter().galley(
        egui::pos2(x, rect.center().y - galley.size().y / 2.0),
        galley,
        text_colour,
    );

    if twice && plottable && !kpis {
        app.act(toggle());
    } else if response.clicked() {
        let modifiers = ui.input(|i| i.modifiers);
        choose_series(app, key, modifiers);
    }
    if response.drag_started() {
        // To where it can be in the tab that is open; and what a script made anywhere in the tree.
        let onto_page = (plottable && !marks) || (kpis && kind == ScriptKind::Kpi);
        app.tree.drag_keys = dragged_keys(app, key);
        let label = if app.tree.drag_keys.len() > 1 {
            format!("{} ({})", app.legend(key), app.tree.drag_keys.len()).into()
        } else {
            app.legend(key)
        };
        let what = Dragged::Series(key);
        let colour = match app.result(key.file).filter(|_| kpis) {
            Some(d) => Some(Swatch::One(app.row_colours(d)[usize::from(app.dark)])),
            None => app.swatch(key),
        };
        if made.is_some() {
            let drag = || Drag { what, label: label.clone(), colour };
            let label = (!onto_page).then(drag);
            app.tree.carried = Some(Carried { id: key.file, spot: None, label });
        }
        if onto_page {
            app.start_drag(what, label, colour);
        }
    }
    row_menu(app, response, key.into(), label.has(Dimension::File), false);
    if !response.dragged() {
        let unit = units::shown(app.unit_of(key).label());
        let failure = made.and_then(|(_, _, _, failure)| failure);
        let (name, from) = (app.series_name(key), app.where_from(key.into()));
        response.clone().hint_ui(|ui| {
            series_tooltip(ui, &ds, s, (&name, from), unclear, &unit, failure.as_ref());
        });
    }
}

/// The menu a right click on a row opens: the alias of a file or a series, what scripts can make of
/// it, and what puts a series on the map, or takes it off that, where there is one to see. Of a file or
/// a group that `folds` first what opens and closes it; and of a series that is called `by_file` what
/// leads to that, which has no row of its own then.
fn row_menu(app: &mut App, response: &egui::Response, source: MadeOf, by_file: bool, folds: bool) {
    let named = match source {
        MadeOf::Series(key) => Some(Named::Series(key)),
        MadeOf::File(file) => Some(Named::File(file)),
        MadeOf::Group(..) => None,
    };
    let (derives, has_kpis) = (app.can_process(source), app.has_kpis(source));
    let menu = carbon::context_menu(response);
    // Of this row: a file has one over the search, and another in the tree.
    menu.id(response.id.with("menu")).show(|ui| {
        match (folds.then(|| expand_items(ui, app)).flatten(), source) {
            (None, _) | (_, MadeOf::Series(_)) => {}
            (Some(Fold::OpenAll), MadeOf::File(file)) => open_all_in(app, list::file_root(file)),
            (Some(Fold::OpenAll), MadeOf::Group(file, group)) => expand_mdf_group(app, file, group),
            (Some(fold), MadeOf::File(file)) => {
                app.tree.set_open(Node::File(file), matches!(fold, Fold::Open));
            }
            (Some(fold), MadeOf::Group(file, group)) => {
                app.tree.set_open(Node::Group(file, group), matches!(fold, Fold::Open));
            }
        }
        browser_items(ui, app, source);
        if let Some(of) = named {
            alias_items(ui, app, of);
        }
        if derives {
            let item = carbon::menu_item(ui, tr!("post-start"));
            app.tree.drawn.menu.push((tr!("post-start").to_owned(), item.rect));
            if item.hint(tr!("post-start.hint")).clicked() {
                app.act(Action::DeriveDialog(source, None));
                ui.close();
            }
        }
        let item = carbon::menu_item(ui, tr!("ai-ask"));
        app.tree.drawn.menu.push((tr!("ai-ask").to_owned(), item.rect));
        if item.hint(tr!("ai-ask.hint")).clicked() {
            app.act(Action::AskAi(vec![source]));
            ui.close();
        }
        if let Some(d) = app.result(source.file()).filter(|d| app.is_elsewhere(d.id)) {
            let (id, of) = (d.id, d.source);
            let item = carbon::menu_item(ui, tr!("tree-move-back"));
            app.tree.drawn.menu.push((tr!("tree-move-back").to_owned(), item.rect));
            if item.hint(tr!("tree-move-back.hint")).clicked() {
                app.act(Action::PlaceResult(id, Spot::Into(of)));
                ui.close();
            }
        }
        if has_kpis {
            let item = carbon::menu_danger_item(ui, tr!("tree-remove-kpis"));
            app.tree.drawn.menu.push((tr!("tree-remove-kpis").to_owned(), item.rect));
            if item.hint(tr!("tree-remove-kpis.hint")).clicked() {
                app.act(Action::RemoveKpis(source));
                ui.close();
            }
        }
        if by_file {
            let item = carbon::menu_item(ui, tr!("tree-show-file"));
            app.tree.drawn.menu.push((tr!("tree-show-file").to_owned(), item.rect));
            if item.hint(tr!("tree-show-file.hint")).clicked() {
                let file = app.root(source.file());
                app.act(Action::Select(Selection::File(file)));
                ui.close();
            }
        }
        if let MadeOf::Series(key) = source {
            series_items(ui, app, key);
        }
    });
}

/// Filter, select and plot, as the channel browser has it.
fn browser_items(ui: &mut Ui, app: &mut App, source: MadeOf) {
    if let MadeOf::Series(key) = source {
        if !app.tree.chosen.contains(&key) {
            app.tree.chosen.clear();
            app.tree.chosen.insert(key);
        }
        let value = |dimension| (dimension, value_of(app, key, dimension).unwrap_or_default());
        let has_groups = app.tree.view.has_groups;
        let filters: Vec<_> = Dimension::there(has_groups).into_iter().map(value).collect();
        if filters.iter().any(|(_, value)| !value.is_empty()) {
            let title = tr!("tree-filter-menu");
            let item = carbon::submenu(ui, title, None, |ui| {
                for (dimension, value) in &filters {
                    if value.is_empty() {
                        continue;
                    }
                    let only = format!("{} = {value}", browser::dim_label(*dimension));
                    let entry = carbon::menu_item(ui, &only);
                    app.tree.drawn.menu.push((only, entry.rect));
                    if entry.clicked() {
                        app.tree.view.filter.allow_only(*dimension, value.clone());
                        ui.close();
                    }
                    let hide = format!("{} ≠ {value}", browser::dim_label(*dimension));
                    let entry = carbon::menu_item(ui, &hide);
                    app.tree.drawn.menu.push((hide, entry.rect));
                    if entry.clicked() {
                        app.tree.view.filter.hide(*dimension, value.clone());
                        ui.close();
                    }
                }
            });
            app.tree.drawn.menu.push((title.to_owned(), item.rect));
        }
        carbon::menu_divider(ui);
    }
    clear_filters_item(ui, app);
    let item = carbon::menu_item(ui, tr!("tree-select-visible"));
    app.tree.drawn.menu.push((tr!("tree-select-visible").to_owned(), item.rect));
    if item.hint(tr!("tree-select-visible.hint")).clicked() {
        let keys: Vec<SeriesKey> = match source {
            MadeOf::File(_) | MadeOf::Group(..) => keys_of_made(app, source),
            MadeOf::Series(_) => {
                visible_series(app).into_iter().filter(|key| is_channel(app, *key)).collect()
            }
        };
        take_chosen(app, keys, ui.input(|i| i.modifiers.ctrl || i.modifiers.command));
        ui.close();
    }
    if matches!(source, MadeOf::Series(_)) {
        let hide = carbon::menu_item(ui, tr!("tree-hide-selected"));
        app.tree.drawn.menu.push((tr!("tree-hide-selected").to_owned(), hide.rect));
        if hide.clicked() {
            let ids: Vec<_> = chosen_or_focus(app);
            app.tree.view.filter.hide_channels(&ids);
            app.tree.chosen.retain(|key| !ids.contains(key));
            ui.close();
        }
        let exclusive = carbon::menu_item(ui, tr!("tree-exclusive"));
        app.tree.drawn.menu.push((tr!("tree-exclusive").to_owned(), exclusive.rect));
        if exclusive.clicked() {
            let ids: Vec<_> = chosen_or_focus(app);
            app.tree.view.filter.allow_only_channels(&ids);
            ui.close();
        }
    }
    plot_items(ui, app, |app| match source {
        MadeOf::Series(_) => chosen_or_focus(app),
        MadeOf::File(_) | MadeOf::Group(..) => keys_of_made(app, source),
    });
}

/// The plot submenu, for the channels that `of` finds.
fn plot_items(ui: &mut Ui, app: &mut App, of: impl Fn(&App) -> Vec<SeriesKey>) {
    use crate::layout::GroupMode::Same;
    if app.on_kpis() {
        return;
    }
    carbon::menu_divider(ui);
    type Plot = fn(&mut App, Vec<SeriesKey>);
    let all: [(&str, Plot); 5] = [
        (tr!("tree-plot-own"), |app, keys| plot_these(app, keys, None)),
        (tr!("tree-plot-one"), |app, keys| plot_these(app, keys, Some(Same))),
        (tr!("tree-plot-unit"), |app, keys| plot_these_by(app, keys, Dimension::Unit)),
        (tr!("tree-plot-name"), |app, keys| plot_these_by(app, keys, Dimension::Channel)),
        (tr!("tree-same-name"), plot_same_name_of),
    ];
    let title = tr!("tree-plot-menu");
    let item = carbon::submenu(ui, title, None, |ui| {
        for (label, plot) in all {
            let entry = carbon::menu_item(ui, label);
            app.tree.drawn.menu.push((label.to_owned(), entry.rect));
            if entry.clicked() {
                let keys = of(app);
                plot(app, keys);
                ui.close();
            }
        }
    });
    app.tree.drawn.menu.push((title.to_owned(), item.rect));
    carbon::menu_divider(ui);
}

/// The channels a file or a group of it holds, as Select All takes them.
fn keys_of_made(app: &App, source: MadeOf) -> Vec<SeriesKey> {
    let selectable = app.tree.selectable.iter().copied();
    match source {
        MadeOf::File(file) if app.tree.branch.find(list::file_root(file)).is_some() => {
            channels_under(app, list::file_root(file))
        }
        MadeOf::File(file) => selectable.filter(|key| key.file == file).collect(),
        MadeOf::Group(file, _) => {
            selectable.filter(|key| key.file == file && app.is_from(*key, source)).collect()
        }
        MadeOf::Series(key) => vec![key],
    }
}

/// What sets and removes an alias.
fn alias_items(ui: &mut Ui, app: &mut App, of: Named) {
    let set = carbon::menu_item(ui, tr!("tree-set-alias"));
    app.tree.drawn.menu.push((tr!("tree-set-alias").to_owned(), set.rect));
    if set.hint(tr!("tree-set-alias.hint")).clicked() {
        app.act(Action::AliasDialog(of));
        ui.close();
    }
    if app.aliases.of(of).is_some() {
        let remove = carbon::menu_danger_item(ui, tr!("tree-remove-alias"));
        app.tree.drawn.menu.push((tr!("tree-remove-alias").to_owned(), remove.rect));
        if remove.clicked() {
            app.act(Action::SetAlias(of, String::new()));
            ui.close();
        }
    }
}

/// What a series has in its menu besides.
fn series_items(ui: &mut Ui, app: &mut App, key: SeriesKey) {
    if let Some(d) = app.result(key.file).filter(|d| d.kind == ScriptKind::Highlight) {
        let can = app.can_attach(d.source);
        let (id, attached, shown) = (d.id, d.attached(), d.shown);
        carbon::menu_divider(ui);
        let (name, act) = match shown {
            true => (tr!("tree-highlights-hide"), Action::ShowHighlights(id, false)),
            false => (tr!("tree-highlights-show"), Action::ShowHighlights(id, true)),
        };
        let item = carbon::menu_item(ui, name);
        app.tree.drawn.menu.push((name.to_owned(), item.rect));
        if item.clicked() {
            app.act(act);
            ui.close();
        }
        let (mut acts, mut seen) = (Vec::new(), Vec::new());
        crate::plot_header::colour_items(ui, app, key, &mut acts, &mut seen);
        app.tree.drawn.menu.extend(seen);
        acts.into_iter().for_each(|act| app.act(act));
        if !can {
            return;
        }
        let (name, hint) = match attached {
            false => (tr!("tree-attach"), tr!("tree-attach.hint")),
            true => (tr!("tree-detach"), tr!("tree-detach.hint")),
        };
        let item = carbon::menu_item(ui, name);
        app.tree.drawn.menu.push((name.to_owned(), item.rect));
        if item.hint(hint).clicked() {
            app.act(Action::AttachHighlights(id, !attached));
            ui.close();
        }
        return;
    }
    if app.tab != Tab::Geospatial || !app.plottable(key) {
        return;
    }
    carbon::menu_divider(ui);
    let (name, hint, act) = match app.geo.on_map().contains(&key) {
        false => {
            let hint = tr!("tree-add-to-map.hint");
            (tr!("tree-add-to-map"), hint, Action::AddToMap(vec![key]))
        }
        true => (tr!("tree-off-map"), tr!("tree-off-map.hint"), Action::TakeOffMap(key)),
    };
    let item = carbon::menu_item(ui, name);
    app.tree.drawn.menu.push((name.to_owned(), item.rect));
    if item.hint(hint).clicked() {
        app.act(act);
        ui.close();
    }
}

/// An alias while it is asked for.
#[derive(Clone, Debug)]
pub struct AliasDraft {
    of: Named,
    alias: String,
    /// Not shown yet: its field takes the keys once it is.
    fresh: bool,
}

impl AliasDraft {
    pub fn new(of: Named, alias: String) -> AliasDraft {
        AliasDraft { of, alias, fresh: true }
    }
}

/// The dialog that asks for the alias of a file or a series, while it is open.
pub fn alias_dialog(ctx: &egui::Context, app: &mut App) {
    let Some(mut draft) = app.alias_draft.take() else { return };
    let (heading, name) = match draft.of {
        Named::File(id) => (tr!("tree-alias-of-file"), app.file(id).map(OpenFile::name)),
        Named::Series(key) => (tr!("tree-alias-of-series"), app.info(key).map(|s| s.name.clone())),
    };
    // It can be closed, or run anew by a script, behind the dialog.
    let Some(name) = name else { return };
    const WIDTH: f32 = 400.0;
    let mut answer = None;
    let modal = carbon::modal(ctx, "alias", WIDTH, |ui| {
        let field = carbon::modal_body(ui, heading, |ui| {
            ui.label(carbon::key(ui, name));
            let size = Vec2::new(WIDTH - 32.0, 40.0);
            carbon::name_field(
                ui,
                &mut draft.alias,
                "alias",
                tr!("tree-alias-none"),
                size,
                |text| Name::alias(text),
            )
        });
        if std::mem::take(&mut draft.fresh) {
            field.request_focus();
            // What is there is written over, or moved into.
            let mut state = egui::TextEdit::load_state(ctx, field.id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(draft.alias.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            state.store(ctx, field.id);
        }
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            answer = Some(true);
        }
        let [cancel, set] =
            carbon::modal_buttons(ui, WIDTH, tr!("common-cancel"), tr!("tree-alias-go"));
        if cancel.clicked() {
            answer = Some(false);
        }
        if set.clicked() {
            answer = Some(true);
        }
        app.tree.drawn.alias = Some([field.rect, cancel.rect, set.rect]);
    });
    if answer.is_none() && carbon::left(&modal) {
        answer = Some(false);
    }
    match answer {
        None => app.alias_draft = Some(draft),
        Some(false) => {}
        Some(true) => app.act(Action::SetAlias(draft.of, draft.alias.trim().to_owned())),
    }
}

fn series_tooltip(
    ui: &mut Ui,
    ds: &Dataset,
    s: &SeriesInfo,
    (name, from): (&Name, String),
    unclear: bool,
    unit: &str,
    failure: Option<&post::Failure>,
) {
    let t = carbon::of(ui);
    let ground = carbon::hint_ground(ui);
    ui.label(name.job_on(&carbon::semibold(carbon::BODY), t.text_primary, ground));
    ui.label(carbon::key(ui, from));
    let unit = if unit.is_empty() { String::new() } else { format!(" · {unit}") };
    let facts = tr!("tree-facts", type = s.dtype.to_string(), n = s.len, unit = unit);
    ui.label(carbon::numbers_in(&facts, carbon::BODY, t.text_primary));
    if let Some(c) = &s.comment {
        ui.label(c);
    }
    if let Some(failure) = failure {
        ui.label(RichText::new(&failure.text).color(t.text_error));
    }
    if unclear {
        if let Some(tb) = ds.time_base(s.time_base) {
            carbon::warning_label(
                ui,
                RichText::new(text::quoted(tb.note.as_deref().unwrap_or(tr!("tree-time-guess"))))
                    .color(t.text_warning),
            );
        }
    }
    let hint = if !s.dtype.is_plottable() {
        tr!("tree-tooltip-not-plottable")
    } else {
        tr!("tree-tooltip-plot")
    };
    ui.label(carbon::key(ui, hint));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::channels::By;
    use crate::figure::Dress;
    use crate::files::Status;
    use crate::layout::GroupMode;
    use std::time::{Duration, Instant};

    fn frame(ctx: &egui::Context, app: &mut App) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            ..Default::default()
        };
        ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
    }

    fn click_at(ctx: &egui::Context, app: &mut App, pos: egui::Pos2) {
        for pressed in [true, false] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
        }
        frame(ctx, app);
    }

    fn click_with(
        ctx: &egui::Context,
        app: &mut App,
        pos: egui::Pos2,
        button: egui::PointerButton,
    ) {
        for pressed in [true, false] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
        }
        frame(ctx, app);
    }

    fn plot_from_menu(ctx: &egui::Context, app: &mut App, pos: egui::Pos2) {
        click_with(ctx, app, pos, egui::PointerButton::Secondary);
        let submenu = app
            .tree
            .drawn
            .menu
            .iter()
            .find(|(name, _)| name == "Plot")
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("Plot: {:?}", app.tree.drawn.menu));
        let hover = |ctx: &egui::Context, app: &mut App, at: egui::Pos2| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events: vec![egui::Event::PointerMoved(at)],
                ..Default::default()
            };
            ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
        };
        hover(ctx, app, submenu.center());
        frame(ctx, app);
        hover(ctx, app, submenu.right_center() - egui::vec2(4.0, 0.0));
        frame(ctx, app);
        let inner = app
            .tree
            .drawn
            .menu
            .iter()
            .find(|(name, _)| name == "Each on Its Own")
            .map(|(_, rect)| rect.center())
            .unwrap_or_else(|| panic!("Each on Its Own: {:?}", app.tree.drawn.menu));
        click_at(ctx, app, inner);
    }

    fn opened() -> (App, egui::Context) {
        let mut app = App::new();
        let ctx = egui::Context::default();
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/generated/rpc3/many_channels.rsp");
        app.open(path);
        let start = Instant::now();
        loop {
            app.poll();
            frame(&ctx, &mut app);
            let ready =
                app.files.iter().all(|f| matches!(f.status, Status::Ready | Status::Failed(_)));
            if ready && app.tree.listed.len() > 4 {
                return (app, ctx);
            }
            assert!(start.elapsed() < Duration::from_secs(15), "the channel list did not appear");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn ctrl_select_all_adds_to_the_selection() {
        let (mut app, _) = opened();
        let keys = app.tree.listed.clone();
        take_chosen(&mut app, vec![keys[0]], false);
        take_chosen(&mut app, vec![keys[1], keys[2]], true);
        assert!(app.tree.chosen.contains(&keys[0]));
        assert!(app.tree.chosen.contains(&keys[1]));
        assert!(app.tree.chosen.contains(&keys[2]));
        take_chosen(&mut app, vec![keys[3]], false);
        assert_eq!(app.tree.chosen.len(), 1);
        assert!(app.tree.chosen.contains(&keys[3]));
    }

    #[test]
    fn each_unit_is_one_plot_with_a_shared_axis() {
        let (mut app, ctx) = opened();
        let keys: Vec<_> = app.tree.listed.iter().copied().take(8).collect();
        plot_these_by(&mut app, keys, Dimension::Unit);
        frame(&ctx, &mut app);
        let groups: Vec<_> = app.pane.model.items.iter().filter(|i| i.is_group()).collect();
        assert!(!groups.is_empty());
        assert!(groups.iter().all(|g| g.mode == GroupMode::Same));
        let units: HashSet<_> = groups
            .iter()
            .flat_map(|g| g.members.iter().map(|&k| app.unit_of(k).label().to_owned()))
            .collect();
        assert_eq!(units.len(), groups.len());
    }

    #[test]
    fn a_drag_of_a_chosen_row_carries_the_visible_selection() {
        let (mut app, _) = opened();
        let keys = app.tree.listed.clone();
        take_chosen(&mut app, vec![keys[0], keys[2], keys[1]], false);
        let carried = dragged_keys(&app, keys[2]);
        assert_eq!(carried, vec![keys[0], keys[1], keys[2]]);
        assert_eq!(dragged_keys(&app, keys[3]), vec![keys[3]]);
    }

    #[test]
    fn only_visible_lists_the_plotted_channels() {
        let (mut app, ctx) = opened();
        let all = app.tree.listed.len();
        let key = app.tree.listed[0];
        app.act(Action::Plot(key));
        frame(&ctx, &mut app);
        app.tree.filters.only_plotted = true;
        frame(&ctx, &mut app);
        assert!(app.tree.listed.len() < all);
        assert!(app.tree.listed.contains(&key));
        app.tree.filters.only_plotted = false;
        frame(&ctx, &mut app);
        assert_eq!(app.tree.listed.len(), all);
    }

    #[test]
    fn a_curve_picked_in_the_plot_is_chosen_in_the_browser() {
        let (mut app, ctx) = opened();
        frame(&ctx, &mut app);
        let a = app.tree.listed[0];
        let b = app.tree.listed[1];
        app.act(Action::Plot(a));
        app.act(Action::Plot(b));
        app.act(Action::Pick(a));
        frame(&ctx, &mut app);
        assert!(app.tree.chosen.contains(&a));
        assert_eq!(app.selection, Selection::Series(a));
        app.act(Action::Pick(b));
        frame(&ctx, &mut app);
        assert_eq!(app.tree.chosen.len(), 1);
        assert!(app.tree.chosen.contains(&b));
        assert_eq!(app.selection, Selection::Series(b));
        assert!(Dress::of(&app, b).lit);
        assert!(!Dress::of(&app, a).lit);
    }

    #[test]
    fn highlighting_brings_the_curve_to_the_front() {
        let (mut app, ctx) = opened();
        frame(&ctx, &mut app);
        let a = app.tree.listed[0];
        let b = app.tree.listed[1];
        app.act(Action::Plot(a));
        app.act(Action::Plot(b));
        let start = Instant::now();
        loop {
            app.poll();
            frame(&ctx, &mut app);
            let ready = |key| matches!(app.data.get(&key), Some(SeriesData::Ready(_)));
            if ready(a) && ready(b) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(15), "the plotted channels did not load");
            std::thread::sleep(Duration::from_millis(10));
        }
        app.act(Action::Pick(a));
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        assert!(app.tree.chosen.contains(&a), "the picked channel stays chosen");
        let recipe = crate::figure::recipe(&app, &[a, b], None, &std::collections::HashMap::new());
        let keys: Vec<_> = recipe.lines.iter().map(|line| line.key).collect();
        assert_eq!(keys, vec![a, b], "the samples stay in plot order");
        let (row_a, line_a) = app.pane.line_of(a).expect("a plotted");
        let (row_b, line_b) = app.pane.line_of(b).expect("b plotted");
        let figure = app.pane.figure(row_a).expect("figure");
        assert!(figure.line_bool(line_a, "front").unwrap());
        assert_eq!(figure.line_number(line_a, "casingWidth").unwrap(), crate::figure::HALO_W);
        if row_a == row_b {
            let scene = app.pane.scene(row_a).expect("scene");
            let casing = scene.lines.iter().find(|line| line.casing).expect("casing");
            let drawn =
                scene.lines.iter().find(|line| line.line == line_a && !line.casing).expect("line");
            assert!(
                casing.colour.red > drawn.colour.red
                    || casing.colour.green > drawn.colour.green
                    || casing.colour.blue > drawn.colour.blue,
                "the casing is lighter than the line"
            );
            assert!(
                casing.colour.red < 0.999
                    || casing.colour.green < 0.999
                    || casing.colour.blue < 0.999,
                "the casing is not white"
            );
        }
        let other = app.pane.figure(row_b).expect("figure");
        assert!(!other.line_bool(line_b, "front").unwrap());
        if row_a == row_b {
            let scene = app.pane.scene(row_a).expect("scene");
            let drawn: Vec<_> =
                scene.lines.iter().filter(|line| !line.casing).map(|line| line.line).collect();
            assert_eq!(drawn.last().copied(), Some(line_a), "the marked curve is drawn last");
        }
        app.act(Action::Pick(b));
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        assert!(app.tree.chosen.contains(&b), "the newly picked channel stays chosen");
        let figure = app.pane.figure(row_a).expect("figure");
        assert!(!figure.line_bool(line_a, "front").unwrap());
        let other = app.pane.figure(row_b).expect("figure");
        assert!(other.line_bool(line_b, "front").unwrap());
        if row_a == row_b {
            let scene = app.pane.scene(row_a).expect("scene");
            let drawn: Vec<_> =
                scene.lines.iter().filter(|line| !line.casing).map(|line| line.line).collect();
            assert_eq!(drawn.last().copied(), Some(line_b), "the marked curve is drawn last");
            assert_eq!(drawn.first().copied(), Some(line_a), "the unmarked curve keeps plot order");
        }
    }

    fn opened_files(paths: &[&str]) -> (App, egui::Context) {
        let mut app = App::new();
        app.tree.view.open(By::One(Dimension::File));
        let ctx = egui::Context::default();
        for path in paths {
            let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../testdata/generated")
                .join(path);
            app.open(path);
        }
        let start = Instant::now();
        loop {
            app.poll();
            frame(&ctx, &mut app);
            let ready =
                app.files.iter().all(|f| matches!(f.status, Status::Ready | Status::Failed(_)));
            if ready && !app.tree.branch.groups().is_empty() {
                return (app, ctx);
            }
            assert!(start.elapsed() < Duration::from_secs(15), "the channel tree did not appear");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn select_all_on_a_file_root_takes_only_that_file() {
        let (mut app, _) = opened_files(&["hdf5/runs.h5", "hdf5/runs_latest.h5"]);
        let roots: Vec<_> = app.tree.branch.groups().iter().filter_map(|g| g.file).collect();
        assert!(roots.len() >= 2, "two file roots: {roots:?}");
        let first = roots[0];
        let keys = channels_under(&app, list::file_root(first));
        assert!(!keys.is_empty());
        assert!(keys.iter().all(|key| key.file == first));
        take_chosen(&mut app, keys.clone(), false);
        assert_eq!(app.tree.chosen.len(), keys.len());
        assert!(app.tree.chosen.iter().all(|key| key.file == first));
        let other: Vec<_> =
            app.tree.selectable.iter().copied().filter(|key| key.file != first).collect();
        assert!(!other.is_empty());
        assert!(other.iter().all(|key| !app.tree.chosen.contains(key)));
    }

    #[test]
    fn select_all_on_a_nested_file_stays_in_that_branch() {
        let (mut app, ctx) = opened_files(&["hdf5/runs.h5", "hdf5/runs_latest.h5"]);
        app.tree.view.group_by(&[Dimension::Unit, Dimension::File]);
        frame(&ctx, &mut app);
        let units = app.tree.branch.groups();
        let (unit, file) = units
            .iter()
            .find_map(|unit| Some((unit, unit.below.groups().first()?)))
            .expect("a file under a unit");
        let keys = channels_under(&app, file.id);
        assert!(!keys.is_empty());
        let under_unit = unit.below.keys();
        assert!(keys.iter().all(|key| under_unit.contains(key) && Some(key.file) == file.file));
        let others = units.iter().filter(|other| other.id != unit.id);
        let elsewhere: Vec<_> = others.flat_map(|other| other.below.keys()).collect();
        assert!(
            elsewhere.iter().all(|key| !keys.contains(key)),
            "the nested file took leaves from another unit: {elsewhere:?}"
        );
        take_chosen(&mut app, keys.clone(), false);
        assert_eq!(app.tree.chosen.len(), keys.len());
    }

    #[test]
    fn a_click_on_a_nested_file_marks_only_that_node() {
        let (mut app, ctx) = opened_files(&["hdf5/runs.h5", "hdf5/runs_latest.h5"]);
        app.tree.view.group_by(&[Dimension::Unit, Dimension::File]);
        frame(&ctx, &mut app);
        expand_all(&mut app);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let units = app.tree.branch.groups().iter();
        let same_file: Vec<_> =
            units.flat_map(|unit| unit.below.groups()).map(|file| (file.id, file.file)).collect();
        let (first_id, file_id) = same_file
            .iter()
            .find(|(id, file)| {
                file.is_some()
                    && same_file.iter().any(|(other, other_file)| other != id && other_file == file)
            })
            .cloned()
            .expect("the same file under two units");
        let other_id = same_file
            .iter()
            .find(|(id, file)| *file == file_id && id != &first_id)
            .map(|(id, _)| *id)
            .expect("the other nested file");
        let rect = app
            .tree
            .drawn
            .dims
            .iter()
            .find(|(id, _)| id == &first_id)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("nested file {first_id}: {:?}", app.tree.drawn.dims));
        click_at(&ctx, &mut app, rect.center());
        assert_eq!(app.tree.marked_group, Some(first_id));
        assert_ne!(app.tree.marked_group, Some(other_id));
        if let Some(file) = file_id {
            assert_eq!(app.selection, Selection::File(file));
        }
    }

    #[test]
    fn a_click_on_a_unit_marks_only_that_node() {
        let (mut app, ctx) = opened_files(&["hdf5/runs.h5", "hdf5/runs_latest.h5"]);
        app.tree.view.group_by(&[Dimension::File, Dimension::Unit]);
        frame(&ctx, &mut app);
        expand_all(&mut app);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let files = app.tree.branch.groups().iter();
        let units: Vec<_> = files
            .flat_map(|file| file.below.groups())
            .map(|unit| (unit.id, unit.name.clone()))
            .collect();
        let (first_id, name) = units
            .iter()
            .find(|(id, name)| {
                units.iter().any(|(other, other_name)| other != id && other_name == name)
            })
            .cloned()
            .expect("the same unit under two files");
        let other_id = units
            .iter()
            .find(|(id, other_name)| other_name == &name && id != &first_id)
            .map(|(id, _)| *id)
            .expect("the other unit");
        let rect = app
            .tree
            .drawn
            .dims
            .iter()
            .find(|(id, _)| id == &first_id)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("unit {first_id}: {:?}", app.tree.drawn.dims));
        click_at(&ctx, &mut app, rect.center());
        assert_eq!(app.tree.marked_group, Some(first_id));
        assert_ne!(app.tree.marked_group, Some(other_id));
    }

    #[test]
    fn plot_from_a_file_node_draws_its_channels_without_select_all() {
        let (mut app, ctx) = opened_files(&["hdf5/runs.h5"]);
        frame(&ctx, &mut app);
        let file = app.files[0].id;
        let keys = app.tree.branch.find(list::file_root(file)).expect("file root").below.keys();
        assert!(!keys.is_empty());
        assert!(app.tree.chosen.is_empty());
        let rect = app
            .tree
            .drawn
            .rows
            .iter()
            .find(|(of, _)| *of == MadeOf::File(file))
            .map(|(_, rect)| *rect)
            .expect("file row");
        plot_from_menu(&ctx, &mut app, rect.center());
        for key in &keys {
            let wanted = app.fits_tab(*key) && is_channel(&app, *key);
            let said = if wanted { "is plotted" } else { "stays off: it is no channel" };
            assert_eq!(app.is_plotted(*key), wanted, "{key:?} under the file {said}");
        }
        assert!(keys.iter().any(|key| app.is_plotted(*key)), "some of the file is plotted");
    }

    #[test]
    fn plot_from_a_unit_node_draws_its_channels_without_select_all() {
        let (mut app, ctx) = opened_files(&["hdf5/runs.h5"]);
        app.tree.view.open(By::One(Dimension::Unit));
        frame(&ctx, &mut app);
        expand_all(&mut app);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let unit = app.tree.branch.groups().first().expect("a unit");
        let (id, keys) = (unit.id, unit.below.keys());
        assert!(!keys.is_empty());
        assert!(app.tree.chosen.is_empty());
        let rect = app
            .tree
            .drawn
            .dims
            .iter()
            .find(|(of, _)| of == &id)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("unit {id}: {:?}", app.tree.drawn.dims));
        plot_from_menu(&ctx, &mut app, rect.center());
        for key in &keys {
            let wanted = app.fits_tab(*key) && is_channel(&app, *key);
            let said = if wanted { "is plotted" } else { "stays off: it is no channel" };
            assert_eq!(app.is_plotted(*key), wanted, "{key:?} under the unit {said}");
        }
        assert!(keys.iter().any(|key| app.is_plotted(*key)), "some of the unit is plotted");
        let others: Vec<_> = app
            .tree
            .selectable
            .iter()
            .copied()
            .filter(|key| !keys.contains(key) && app.fits_tab(*key))
            .collect();
        assert!(
            others.iter().all(|key| !app.is_plotted(*key)),
            "plotting a unit left other units unplotted: {others:?}"
        );
    }
}
