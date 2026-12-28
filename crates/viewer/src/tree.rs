//! The left panel: every opened file and its series, a search over them, and the boxes
//! that put a series into the plot. A file with CAN frames has a DBC tag beside its name,
//! green once a DBC decodes them. A series has an icon to process it with a script, and what
//! scripts made of it ([`crate::post`]) is listed under it, or wherever it was dragged
//! ([`crate::post::place`]). Under the row that is selected there is a line for what can be made of
//! that in the tab that is open ([`crate::post::adds`]). A right click on a file or a series gives
//! it an alias. The other way round, what the files have in common is together ([`inverted`]). Drawn
//! as Carbon's tree view, extra small.
//!
//! The tree is flattened into rows, rebuilt only when what they depend on changes, and drawn
//! with `show_rows`, so a file of tens of thousands of channels scrolls as fast as one of
//! ten.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::OnceLock;

use egui::text::TextFormat;
use egui::{Align2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2};
use tsmodel::{Dataset, GroupId, GroupKind, SeriesId, SeriesInfo, Unit};

use crate::app::{Action, App, Selection, SeriesData};
use crate::carbon::{self, Button, Hint, Icon, Size};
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

pub mod inverted;
pub mod suggest;

use inverted::{Called, Picked};

/// What of a result's name to highlight; None for one that did not match and is listed for what
/// was made from it, which did.
type Marks = Option<Vec<Range<usize>>>;

/// A series to list.
#[derive(Clone, Copy)]
struct Hit {
    series: SeriesId,
    /// Not so where it is listed for what was made from it.
    matched: bool,
    /// Whether Select All takes it.
    selectable: bool,
}

type Hits = Vec<Hit>;

/// The results to list under each series, a file's or another result, and under groups and files.
type Made = HashMap<MadeOf, Vec<(SeriesKey, Marks)>>;

/// So many series of a file are searched by one thread at a time.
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
    /// Match the comment and the unit as well as the name.
    pub search_comments: bool,
    pub only_plotted: bool,
    pub only_unclear: bool,
    pub hide_unplottable: bool,
    pub hide_empty: bool,
    /// Every series straight under its file, without groups.
    pub flat: bool,
    /// From what the series are called over their groups to the files: see [`inverted`].
    pub inverted: bool,
    pub sort_by_name: bool,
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
    /// What a script makes of all that is called the same.
    Add(Vec<Order>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Node {
    File(FileId),
    Group(FileId, GroupId),
    /// Of the inverted tree.
    Named(u64),
}

/// What a row is of, by which it is found wherever in the list it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowOf {
    Source(MadeOf),
    /// The series of several files that are called the same, by the [`Node::Named`] they are under.
    Named(u64),
}

impl From<MadeOf> for RowOf {
    fn from(of: MadeOf) -> RowOf {
        RowOf::Source(of)
    }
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
        hits: Vec<Range<usize>>,
        /// Whether it is called by its file, as it is in the inverted tree.
        by_file: bool,
    },
    /// In the inverted tree: what the series under it are called, or a group they are in.
    Named {
        called: Called,
        node: u64,
        depth: usize,
        /// Which of [`TreeState::leaves`] these are.
        below: Range<usize>,
        open: bool,
    },
    /// Under an open file that shows no series: why not.
    Empty {
        file: FileId,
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
            Row::Named { .. } | Row::Empty { .. } => None,
        }
    }

    /// What it is known by.
    pub fn is(&self) -> Option<RowOf> {
        match self {
            Row::Named { node, .. } => Some(RowOf::Named(*node)),
            _ => self.of().map(RowOf::Source),
        }
    }

    /// How far in what is listed under it is.
    fn depth_of_results(&self) -> usize {
        match self {
            Row::File { .. } | Row::Empty { .. } => 1,
            Row::Group { depth, .. } | Row::Series { depth, .. } | Row::Named { depth, .. } => {
                depth + 1
            }
        }
    }

    /// How far in the checkbox is of what was made from it.
    pub fn left_of_results(&self) -> f32 {
        indent(self.depth_of_results() - 1)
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
    /// What the user opened or closed by hand; forgotten when the search changes, so the
    /// automatic rule applies again.
    expanded: HashMap<Node, bool>,
    expanded_version: u64,
    built_for: Option<u64>,
    last_query: Option<(String, Filters)>,
    pub rows: Vec<Row>,
    /// The series of the inverted tree, those under one row after the other.
    pub leaves: Vec<SeriesKey>,
    /// The row of these that is selected, while nothing else is.
    pub picked: Option<Picked>,
    /// Series matching the search and filters.
    pub matches: usize,
    /// Those of them Select All plots: every one that can be plotted and is not a time.
    pub selectable: Vec<SeriesKey>,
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
    /// What was clicked twice, where the first click has moved it: see [`Adds::twice`].
    twice: Option<RowOf>,
    drawn_wide: Option<f32>,
    seen: Seen,
    /// What the pointer is on, or on what can be added to it.
    lit: Option<RowOf>,
    pub units: Vec<(String, usize)>,
    /// What `units` were counted for: the files' state and the units set by hand.
    units_for: Option<u64>,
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
    /// And whether the tree is inverted.
    pub inverted: Option<Rect>,
    pub files: Vec<(FileId, Rect)>,
    pub groups: Vec<(FileId, GroupId, Rect)>,
    pub series: Vec<(SeriesKey, Rect, String)>,
    /// The AI labels before the names of what an AI had a part in.
    pub ai: Vec<(SeriesKey, Rect)>,
    /// All of the row of each file, group and series.
    pub rows: Vec<(MadeOf, Rect)>,
    /// Of the inverted tree what each row is called that is no series, how many groups there are on
    /// the way to it, and all of it.
    pub named: Vec<(String, usize, Rect)>,
    /// In the KPIs tab the × that removes the KPIs of a series or a group.
    pub kpis: Vec<(MadeOf, Rect)>,
    /// What is in the menu a right click opened.
    pub menu: Vec<(String, Rect)>,
    /// The dialog that asks for an alias: its field, and what leaves it and what sets it.
    pub alias: Option<[Rect; 3]>,
}

/// What a unit is filtered by: its UCUM code, so `km/h` and `kph` are one entry.
pub fn unit_key(unit: &Unit) -> String {
    unit_text(unit).to_owned()
}

fn unit_text(unit: &Unit) -> &str {
    unit.ucum.as_deref().or(unit.raw.as_deref()).unwrap_or_default()
}

impl TreeState {
    pub fn toggle(&mut self, node: Node, open: bool) {
        self.expanded.insert(node, !open);
        self.expanded_version += 1;
    }

    /// Whether the user's search or filters narrow the list.
    pub fn searching(&self) -> bool {
        !Pattern::new(&self.search, false).is_empty() || self.filters.narrows()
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
        // Of the tree the other way round all is opened on its own.
        let filters = Filters { inverted: false, ..self.filters.clone() };
        let query = (self.search.clone(), filters);
        if self.last_query.as_ref() != Some(&query) {
            self.expanded.clear();
            self.last_query = Some(query);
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
        self.expanded_version.hash(&mut h);
        aliases.changes().hash(&mut h);
        by_alias.hash(&mut h);
        if self.filters.only_plotted {
            plotted.hash(&mut h);
        }
        let key = h.finish();
        if self.built_for == Some(key) {
            return;
        }
        self.built_for = Some(key);
        if self.units_for != units_for {
            self.units_for = units_for;
            self.units = count_units(app_files, results, assigned);
        }
        self.build(app_files, results, plotted, assigned, aliases, by_alias);
        // What is under the row that is selected may be something else now.
        self.picked = self.picked.take().and_then(|was| {
            self.rows.iter().find_map(|row| match row {
                Row::Named { called, node, depth, below, .. } if *node == was.node => {
                    let below = self.leaves[below.clone()].to_vec();
                    Some(Picked { called: *called, node: *node, depth: *depth, below })
                }
                _ => None,
            })
        });
    }

    fn build(
        &mut self,
        files: &[OpenFile],
        results: &[Derived],
        plotted: &[SeriesKey],
        assigned: &HashMap<SeriesKey, Unit>,
        aliases: &Aliases,
        by_alias: bool,
    ) {
        let pattern = Pattern::new(&self.search, self.filters.case_sensitive);
        let searching = !pattern.is_empty() || self.filters.narrows();
        let f = &self.filters;

        // What was made by scripts matches as a series does, and then keeps what it is under in
        // the list, matching or not. It is found by its name here and by its source's.
        let places = Places::of(files, results);
        let within = Within::of(f, files);
        let mut matching = suggest::Matches::default();
        let elsewhere = |d: &&Derived| places.under(d.id) != Some(d.source);
        let elsewhere: HashSet<FileId> = results.iter().filter(elsewhere).map(|d| d.id).collect();
        let mut marks: HashMap<FileId, Marks> = HashMap::new();
        for d in results {
            let up = |id: &FileId| places.under(*id).map(MadeOf::file);
            let ways: Vec<FileId> = std::iter::successors(Some(d.id), up).collect();
            let root = ways.last().copied().unwrap_or(d.id);
            // What of its file it is under in the end.
            let of = ways.iter().rev().find_map(|id| places.under(*id));
            let s = &d.dataset.series[0];
            let unit = assigned.get(&d.key()).unwrap_or(&s.unit);
            let passes = f.file.is_none_or(|id| id == root)
                && within.as_ref().is_none_or(|w| of.is_some_and(|of| w.has(files, of)))
                && passes(f, &d.dataset, s, d.key(), unit, plotted, d.handle.is_some());
            let found = passes.then(|| {
                let alias = aliases.of(Named::Series(d.key()));
                if !pattern.is_empty() && Name::found(&pattern, alias, &s.name, by_alias) {
                    matching.offer(&pattern, alias.filter(|_| by_alias), &s.name);
                }
                Name::find(&pattern, alias, &listed_as(d, &elsewhere), by_alias).or_else(|| {
                    let whole = pattern.matches(&s.name) || besides(&pattern, f, s);
                    whole.then(Vec::new)
                })
            });
            marks.insert(d.id, found.flatten());
        }
        self.matches = marks.values().flatten().count();
        let mut made = Made::new();
        let of_files: HashSet<MadeOf> = results.iter().filter_map(|d| places.under(d.id)).collect();
        for of in of_files.into_iter().filter(|of| places.under(of.file()).is_none()) {
            keep(&mut made, results, &places, &mut marks, of);
        }
        self.elsewhere = elsewhere;

        // What matches, file by file.
        let mut found: Vec<(FileId, Hits)> = Vec::new();
        for file in files {
            let limit = f.file.or(within.as_ref().map(|w| w.file));
            if limit.is_some_and(|id| id != file.id) {
                continue;
            }
            let Some(ds) = &file.dataset else {
                found.push((file.id, Vec::new()));
                continue;
            };
            // In parallel where there are many: a file may hold hundreds of thousands, and
            // they are gone through with every key typed.
            type Part<'a> = (&'a [SeriesInfo], OnceLock<(Hits, suggest::Matches)>);
            let parts: Vec<Part<'_>> =
                ds.series.chunks(AT_ONCE).map(|part| (part, OnceLock::new())).collect();
            tsmodel::parallel(&parts, |(part, out)| {
                let mut hits = Vec::new();
                let mut matching = suggest::Matches::default();
                for s in *part {
                    let key = SeriesKey { file: file.id, series: s.id };
                    let unit = assigned.get(&key).unwrap_or(&s.unit);
                    let alias = aliases.of(Named::Series(key));
                    let passes = within.as_ref().is_none_or(|w| w.holds(s))
                        && passes(f, ds, s, key, unit, plotted, true);
                    let named = passes && Name::found(&pattern, alias, &s.name, by_alias);
                    if named && !pattern.is_empty() {
                        matching.offer(&pattern, alias.filter(|_| by_alias), &s.name);
                    }
                    let matched = named || (passes && besides(&pattern, f, s));
                    if matched || made.contains_key(&key.into()) {
                        let selectable = matched && s.dtype.is_plottable() && !s.is_master;
                        hits.push(Hit { series: s.id, matched, selectable });
                    }
                }
                let _ = out.set((hits, matching));
            });
            let mut hits = Vec::new();
            for (part, more) in parts.into_iter().filter_map(|(_, out)| out.into_inner()) {
                hits.extend(part);
                matching.and(more);
            }
            found.push((file.id, hits));
        }
        self.suggest.list = match pattern.is_empty() {
            true => Vec::new(),
            false => {
                let listed: Vec<&OpenFile> = files
                    .iter()
                    .filter(|file| found.iter().any(|(id, _)| *id == file.id))
                    .collect();
                let groups = within.as_ref().map(|w| &w.groups);
                let aliases = by_alias.then_some(aliases);
                matching.best(&pattern, &self.search, &listed, groups, aliases)
            }
        };
        self.matches += found.iter().flat_map(|(_, h)| h).filter(|h| h.matched).count();
        self.selectable = Vec::new();
        for (file, hits) in &found {
            for hit in hits {
                let key = SeriesKey { file: *file, series: hit.series };
                if hit.selectable {
                    self.selectable.push(key);
                }
                select_made(&mut self.selectable, &made, key);
            }
        }
        let kpis = results.iter().filter(|d| d.kind == ScriptKind::Kpi).map(|d| d.id);
        let kpis: HashSet<FileId> = kpis.collect();
        self.selectable.retain(|key| !kpis.contains(&key.file));
        let auto_open = self.matches < AUTO_OPEN_BELOW;

        let mut rows = Vec::new();
        self.leaves = Vec::new();
        let mut inverted: Vec<(Listing<'_>, Hits)> = Vec::new();
        for (id, hits) in found {
            let file = files.iter().find(|x| x.id == id).expect("listed above");
            let total = file.dataset.as_ref().map_or(0, |d| d.series.len());
            if let Some(ds) = file.dataset.as_ref().filter(|_| f.inverted && total > 0) {
                let made = &made;
                let list = Listing { ds, file: id, made, pattern: &pattern, aliases, by_alias };
                inverted.push((list, hits));
                continue;
            }
            // A file stays listed when nothing in it matches; it opens by itself only when
            // there is something in it to show, and not so much that it is all one sees.
            let default =
                if searching { auto_open && !hits.is_empty() } else { total <= AUTO_OPEN_BELOW };
            let open = self.expanded.get(&Node::File(id)).copied().unwrap_or(default);
            rows.push(Row::File { file: id, shown: hits.len(), total, open });
            let Some(ds) = &file.dataset else { continue };
            if !open {
                continue;
            }
            let list = Listing { ds, file: id, made: &made, pattern: &pattern, aliases, by_alias };
            // The groups with results, and those these are in.
            let mut kept: HashSet<GroupId> = HashSet::new();
            for of in made.keys() {
                if let MadeOf::Group(file, group) = of {
                    let above = |g: &GroupId| ds.group(*g).and_then(|g| g.parent);
                    let ways = std::iter::successors(Some(*group).filter(|_| *file == id), above);
                    kept.extend(ways.take(ds.groups.len()));
                }
            }
            list.results(&mut rows, 1, MadeOf::File(id));
            if hits.is_empty() && kept.is_empty() {
                if !made.contains_key(&MadeOf::File(id)) {
                    rows.push(Row::Empty { file: id, searching: total > 0 });
                }
                continue;
            }
            let mut hits = hits;
            if f.sort_by_name {
                // By what is read in the row, which begins with the alias.
                hits.sort_by_cached_key(|hit| list.name(hit.series).text().to_lowercase());
            }
            if f.flat || ds.groups.is_empty() {
                for g in ds.groups.iter().filter(|g| kept.contains(&g.id)) {
                    list.results(&mut rows, 1, MadeOf::Group(id, g.id));
                }
                list.series(&mut rows, 1, hits);
                continue;
            }
            self.group_rows(&mut rows, &list, hits, &kept, [searching, auto_open]);
        }
        // A file there is nothing of to be found by is still listed itself, over the others.
        if let Some((first, _)) = inverted.first() {
            let (state, leaves, file) = (&*self, Vec::new(), first.file);
            // An option that leaves some out is not a search: the names stay an overview then.
            let searching = !pattern.is_empty();
            let mut all =
                inverted::Inverting { state, results, searching, auto_open, rows, leaves };
            all.list(&inverted);
            if all.leaves.is_empty() {
                all.rows.push(Row::Empty { file, searching: true });
            }
            (rows, self.leaves) = (all.rows, all.leaves);
        }
        self.rows = rows;
    }

    fn group_rows(
        &self,
        rows: &mut Vec<Row>,
        list: &Listing<'_>,
        hits: Hits,
        kept: &HashSet<GroupId>,
        [searching, auto_open]: [bool; 2],
    ) {
        let ds = list.ds;
        let mut by_group: HashMap<Option<GroupId>, Hits> = HashMap::new();
        for hit in hits {
            let g = ds.series(hit.series).and_then(|s| s.group);
            by_group.entry(g).or_default().push(hit);
        }
        let mut children: HashMap<Option<GroupId>, Vec<GroupId>> = HashMap::new();
        for g in &ds.groups {
            children.entry(g.parent).or_default().push(g.id);
        }
        // Matching series under each group, its subgroups included.
        fn count(
            g: GroupId,
            children: &HashMap<Option<GroupId>, Vec<GroupId>>,
            by_group: &HashMap<Option<GroupId>, Hits>,
            memo: &mut HashMap<GroupId, usize>,
        ) -> usize {
            if let Some(&n) = memo.get(&g) {
                return n;
            }
            let own = by_group.get(&Some(g)).map_or(0, Vec::len);
            let sub: usize = children
                .get(&Some(g))
                .map_or(0, |c| c.iter().map(|&k| count(k, children, by_group, memo)).sum());
            memo.insert(g, own + sub);
            own + sub
        }
        let mut memo = HashMap::new();

        #[allow(clippy::too_many_arguments)]
        fn emit(
            state: &TreeState,
            rows: &mut Vec<Row>,
            list: &Listing<'_>,
            g: GroupId,
            depth: usize,
            children: &HashMap<Option<GroupId>, Vec<GroupId>>,
            by_group: &mut HashMap<Option<GroupId>, Hits>,
            kept: &HashSet<GroupId>,
            memo: &mut HashMap<GroupId, usize>,
            beside: usize,
            open_default: &dyn Fn(usize, usize) -> bool,
        ) {
            let shown = count(g, children, by_group, memo);
            if shown == 0 && !kept.contains(&g) {
                return;
            }
            let within = children.get(&Some(g)).map(Vec::as_slice).unwrap_or_default();
            let there =
                |&&c: &&GroupId| count(c, children, by_group, memo) > 0 || kept.contains(&c);
            let groups = within.iter().filter(there).count();
            let file = list.file;
            let open = state
                .expanded
                .get(&Node::Group(file, g))
                .copied()
                .unwrap_or_else(|| open_default(shown, groups.max(beside)));
            rows.push(Row::Group { file, group: g, depth, shown, open });
            if !open {
                return;
            }
            list.results(rows, depth + 1, MadeOf::Group(file, g));
            if let Some(series) = by_group.remove(&Some(g)) {
                list.series(rows, depth + 1, series);
            }
            for &c in within {
                let (depth, groups) = (depth + 1, groups);
                emit(
                    state,
                    rows,
                    list,
                    c,
                    depth,
                    children,
                    by_group,
                    kept,
                    memo,
                    groups,
                    open_default,
                );
            }
        }

        // `groups`: in the group, or beside it, whichever is more.
        let open_default = |shown: usize, groups: usize| {
            if searching {
                auto_open
            } else {
                shown <= AUTO_OPEN_BELOW && groups <= AUTO_OPEN_GROUPS
            }
        };
        // Series outside any group first, then the groups at the top.
        if let Some(series) = by_group.remove(&None) {
            list.series(rows, 1, series);
        }
        let top = children.get(&None).map(Vec::as_slice).unwrap_or_default();
        let mut there =
            |&&g: &&GroupId| count(g, &children, &by_group, &mut memo) > 0 || kept.contains(&g);
        let beside = top.iter().filter(|g| there(g)).count();
        for &g in top {
            let (groups, memo) = (&mut by_group, &mut memo);
            emit(self, rows, list, g, 1, &children, groups, kept, memo, beside, &open_default);
        }
    }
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

/// Take in the results under something that matched, or have something under them that did.
fn keep(
    made: &mut Made,
    results: &[Derived],
    places: &Places,
    marks: &mut HashMap<FileId, Marks>,
    of: MadeOf,
) {
    for d in places.listed(results, of) {
        let own = d.key().into();
        keep(made, results, places, marks, own);
        let marks = marks.remove(&d.id).flatten();
        if marks.is_some() || made.contains_key(&own) {
            made.entry(of).or_default().push((d.key(), marks));
        }
    }
}

/// What the rows of a file are made of.
struct Listing<'a> {
    ds: &'a Dataset,
    file: FileId,
    made: &'a Made,
    pattern: &'a Pattern,
    aliases: &'a Aliases,
    by_alias: bool,
}

impl Listing<'_> {
    /// The alias and the name of a series.
    fn called(&self, series: SeriesId) -> (Option<&str>, &str) {
        let alias = self.aliases.of(Named::Series(SeriesKey { file: self.file, series }));
        (alias, self.ds.series(series).map_or("", |s| s.name.as_str()))
    }

    fn name(&self, series: SeriesId) -> Name {
        let (alias, name) = self.called(series);
        Name::after(alias, name)
    }

    /// What of its name in the row the search found.
    fn hits(&self, series: SeriesId) -> Vec<Range<usize>> {
        let (alias, name) = self.called(series);
        Name::find(self.pattern, alias, name, self.by_alias).unwrap_or_default()
    }

    /// The rows of some series of the file, each with what was made from it below it.
    fn series(&self, rows: &mut Vec<Row>, depth: usize, hits: Hits) {
        for Hit { series, matched, .. } in hits {
            // What of its name matched is made out only now, for those that are listed.
            let hits = match matched && !self.pattern.is_empty() {
                true => self.hits(series),
                false => Vec::new(),
            };
            let key = SeriesKey { file: self.file, series };
            rows.push(Row::Series { key, depth, hits, by_file: false });
            self.results(rows, depth + 1, key.into());
        }
    }

    /// The rows of what was made from something, each with what was made from that below it.
    fn results(&self, rows: &mut Vec<Row>, depth: usize, of: MadeOf) {
        for (key, marks) in self.made.get(&of).map(Vec::as_slice).unwrap_or_default() {
            let hits = marks.clone().unwrap_or_default();
            rows.push(Row::Series { key: *key, depth, hits, by_file: false });
            self.results(rows, depth + 1, (*key).into());
        }
    }
}

/// What was made from `key` and matched, for Select All.
fn select_made(out: &mut Vec<SeriesKey>, made: &Made, key: SeriesKey) {
    for (result, marks) in made.get(&key.into()).map(Vec::as_slice).unwrap_or_default() {
        if marks.is_some() {
            out.push(*result);
        }
        select_made(out, made, *result);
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

    /// Whether a series of its file is in it.
    fn holds(&self, s: &SeriesInfo) -> bool {
        s.group.is_some_and(|group| self.groups.contains(&group))
    }

    /// Whether what something was made of is.
    fn has(&self, files: &[OpenFile], of: MadeOf) -> bool {
        of.file() == self.file
            && match of {
                MadeOf::File(_) => false,
                MadeOf::Group(_, group) => self.groups.contains(&group),
                MadeOf::Series(key) => {
                    let file = files.iter().find(|x| x.id == key.file);
                    let ds = file.and_then(|x| x.dataset.as_ref());
                    ds.and_then(|ds| ds.series(key.series)).is_some_and(|s| self.holds(s))
                }
            }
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

/// Whether the search finds a series by what else it looks at: its comment and its unit.
fn besides(pattern: &Pattern, f: &Filters, s: &SeriesInfo) -> bool {
    let extra = [s.comment.as_deref(), s.unit.raw.as_deref(), s.unit.ucum.as_deref()];
    f.search_comments && extra.into_iter().flatten().any(|t| pattern.matches(t))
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
/// What the options leave of the panel's height: for a few rows, and the buttons below them.
const LEFT_FOR_LIST: f32 = 240.0;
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

pub fn show(ui: &mut Ui, app: &mut App) {
    app.tree.drawn = Drawn::default();
    let (head, keys) = search_field(ui, app);
    suggest::limits(ui, app);
    let more = carbon::accordion(tr!("tree-options")).id_salt("tree options").no_line();
    // In a low window they are scrolled, for some of the list and what is below it to be there.
    let most = (ui.available_height() - LEFT_FOR_LIST).max(LEFT_FOR_LIST / 2.0);
    let options = |ui: &mut Ui| {
        let area = egui::ScrollArea::vertical().max_height(most).id_salt("tree options scrolled");
        area.show(ui, |ui| options(ui, app));
    };
    let head_of_options = more.show(ui, options).0.rect;
    app.tree.drawn.options = Some(head_of_options);
    ui.add_space(4.0);

    let plotted = app.plotted_here();
    let results = &app.post.results;
    let (units, aliases) = (&app.unit_overrides, &app.aliases);
    let by_alias = app.settings.search_aliases;
    app.tree.refresh(&app.files, results, &plotted, app.generation, units, (aliases, by_alias));
    suggest::menu(ui, app, head, keys);

    let t = carbon::of(ui);
    egui::Panel::bottom("tree bottom")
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
            // Side by side, or one over the other where that is too narrow for what they say.
            let half = ((ui.available_width() - 1.0) / 2.0).floor();
            let need = [tr!("tree-remove-all"), tr!("tree-select-all")]
                .map(|text| Button::primary(text).least_width(ui));
            let beside = !kpis && need.iter().all(|need| *need <= half);
            let half = if beside { half } else { ui.available_width() };
            let layout = match beside {
                true => egui::Layout::left_to_right(egui::Align::Center),
                false => egui::Layout::top_down(egui::Align::Min),
            };
            let size = egui::vec2(ui.available_width(), 0.0);
            ui.allocate_ui_with_layout(size, layout, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::splat(1.0);
                let (any, hint) = match app.on_a_page() {
                    _ if kpis => {
                        (app.kpi.pages.active().root.is_some(), tr!("tree-remove-all-tables"))
                    }
                    true => (!plotted.is_empty(), tr!("tree-remove-all-page")),
                    false => (
                        !plotted.is_empty() || !app.geo.on_map().is_empty(),
                        tr!("tree-remove-all-plots"),
                    ),
                };
                if ui
                    .add_enabled(any, Button::secondary(tr!("tree-remove-all")).width(half))
                    .hint(hint)
                    .clicked()
                {
                    app.act(Action::RemoveAll);
                }
                if !kpis {
                    select_all_button(ui, app, &plotted, half);
                }
            });
        });
    confirm_many(ui, app);

    if app.selection != Selection::None {
        app.tree.picked = None;
    }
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
                    let of = rows[row].is();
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

/// Select All: tick every series listed -- with a search, every one found.
fn select_all_button(ui: &mut Ui, app: &mut App, plotted: &[SeriesKey], width: f32) {
    let any = app.tree.selectable.iter().any(|k| !plotted.contains(k));
    let (hint, disabled) = select_all_hints(app);
    let response = ui
        .add_enabled(any, Button::primary(tr!("tree-select-all")).width(width))
        .hint(hint)
        .hint_disabled(disabled);
    if response.clicked() {
        let keys = select_all(app);
        plot_all(app, keys);
    }
}

/// What it says of itself, and what where there is nothing left for it.
fn select_all_hints(app: &App) -> (&'static str, &'static str) {
    match app.tree.searching() {
        true => (tr!("tree-select-all.hint-found"), tr!("tree-select-all.disabled-found")),
        false => (tr!("tree-select-all.hint"), tr!("tree-select-all.disabled")),
    }
}

/// Plot each of these, once it is asked where they are many.
fn plot_all(app: &mut App, keys: Vec<SeriesKey>) {
    if keys.len() > SELECT_ALL_ASK {
        app.tree.confirm = Some(Confirm::Plot(keys));
    } else {
        app.act(Action::PlotAll(keys));
    }
}

/// The same in the menu of a row, for what is under that: of `below` all that the button would tick.
/// In the KPIs tab there is nothing to tick.
fn select_item(ui: &mut Ui, app: &mut App, below: impl Iterator<Item = SeriesKey>) {
    if app.on_kpis() {
        return;
    }
    let mut left: HashSet<SeriesKey> = app.tree.selectable.iter().copied().collect();
    app.plotted_here().iter().for_each(|key| _ = left.remove(key));
    let keys: Vec<SeriesKey> =
        below.filter(|key| left.contains(key) && app.fits_tab(*key)).collect();
    let (hint, disabled) = select_all_hints(app);
    let item = |ui: &mut Ui| carbon::menu_item(ui, tr!("tree-select-all"));
    let response = ui.add_enabled_ui(!keys.is_empty(), item).inner;
    app.tree.drawn.menu.push((tr!("tree-select-all").to_owned(), response.rect));
    if response.hint(hint).hint_disabled(disabled).clicked() {
        plot_all(app, keys);
        ui.close();
    }
}

/// The series that are under a file or a group in the list, however far down, with what was made of
/// them.
fn listed_in(app: &App, of: MadeOf) -> Vec<SeriesKey> {
    let inside = |key: &SeriesKey| of.series().is_none() && app.is_from(*key, of);
    app.tree.selectable.iter().copied().filter(inside).collect()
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
            Some(Confirm::Add(orders)) => orders.into_iter().for_each(|o| {
                app.act(Action::AddOrder(o));
            }),
            None => {}
        }
    }
}

/// The search, the panel's first line: Carbon's search field from edge to edge of the panel, and no
/// wider -- asked for more than the panel has, it widened that a little with every key typed, until
/// the plots had no room left. Where it is, and the keys for what it suggests.
fn search_field(ui: &mut Ui, app: &mut App) -> (Rect, suggest::Keys) {
    let row = ui.available_rect_before_wrap();
    let head = Rect::from_min_size(row.min, Vec2::new(row.width(), carbon::HEAD_H));
    app.tree.drawn.head = Some(head);
    let wide = head.expand2(Vec2::new(MARGIN, 0.0));
    let mut ui_head = ui.new_child(UiBuilder::new().max_rect(wide));
    let keys = suggest::field(&mut ui_head, app, carbon::HEAD_H);
    // What is below it follows without a gap.
    let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.y, 0.0);
    ui.advance_cursor_after_rect(head);
    ui.spacing_mut().item_spacing.y = gap;
    (wide, keys)
}

/// A Carbon dropdown with its label over it.
fn dropdown(
    ui: &mut Ui,
    label: &str,
    id: &str,
    selected: impl Into<egui::WidgetText>,
    width: f32,
    list: impl FnOnce(&mut Ui),
) {
    ui.label(carbon::key(ui, label));
    carbon::Dropdown::new(id, selected).width(width).height(32.0).show(ui, list);
    ui.add_space(8.0);
}

fn options(ui: &mut Ui, app: &mut App) {
    let f = &mut app.tree.filters;
    let width = ui.available_width();
    ui.spacing_mut().item_spacing.y = 4.0;
    let label = match &f.unit {
        None => tr!("tree-any-unit").to_owned(),
        Some(u) if u.is_empty() => tr!("tree-no-unit").to_owned(),
        Some(u) => u.clone(),
    };
    let units = &app.tree.units;
    dropdown(ui, tr!("tree-unit"), "unit filter", label, width, |ui| {
        carbon::option(ui, &mut f.unit, None, tr!("tree-any-unit"));
        for (u, n) in units {
            let text = if u.is_empty() { tr!("tree-no-unit").to_owned() } else { u.clone() };
            carbon::option(ui, &mut f.unit, Some(u.clone()), format!("{text}  ({n})"));
        }
    });
    // The physical quantity, as units.rs lists it: the six, Other and Unknown, the rest.
    let label = f.quantity.map_or(tr!("tree-any-quantity"), QuantityFilter::label).to_owned();
    dropdown(ui, tr!("tree-quantity"), "quantity filter", label, width, |ui| {
        carbon::option(ui, &mut f.quantity, None, tr!("tree-any-quantity"));
        let any = Pattern::new("", false);
        units::quantity_options(ui, &any, &mut f.quantity, true);
    });
    let aliases = &app.aliases;
    let called = |file: &OpenFile| -> egui::WidgetText {
        let name = Name::after(aliases.of(Named::File(file.id)), &file.name());
        name.job(&carbon::sans(carbon::BODY), egui::Color32::PLACEHOLDER).into()
    };
    let one = f.file.and_then(|id| app.files.iter().find(|x| x.id == id));
    let label = one.map_or_else(|| tr!("tree-all-files").into(), called);
    let files = &app.files;
    let before = f.file;
    dropdown(ui, tr!("tree-file"), "file filter", label, width, |ui| {
        carbon::option(ui, &mut f.file, None, tr!("tree-all-files"));
        for file in files {
            carbon::option(ui, &mut f.file, Some(file.id), called(file));
        }
    });
    if f.file != before && f.group.is_some_and(|(file, _)| f.file != Some(file)) {
        // Nothing is in a group of one file and in another one.
        f.group = None;
    }
    carbon::checkbox(ui, &mut f.case_sensitive, tr!("tree-match-case"));
    let aliases = &mut app.settings.search_aliases;
    let by_alias = carbon::checkbox(ui, aliases, tr!("tree-search-aliases"));
    app.tree.drawn.by_alias = Some(by_alias.rect);
    by_alias.hint(tr!("tree-search-aliases.hint"));
    carbon::checkbox(ui, &mut f.search_comments, tr!("tree-search-comments"));
    carbon::checkbox(ui, &mut f.only_plotted, tr!("tree-only-plotted"));
    carbon::checkbox(ui, &mut f.only_unclear, tr!("tree-only-unclear"));
    carbon::checkbox(ui, &mut f.hide_unplottable, tr!("tree-hide-text"));
    carbon::checkbox(ui, &mut f.hide_empty, tr!("tree-hide-empty"));
    let mut groups = !f.flat;
    carbon::checkbox(ui, &mut groups, tr!("tree-show-groups"));
    f.flat = !groups;
    let inverted = carbon::checkbox(ui, &mut f.inverted, tr!("tree-invert"));
    app.tree.drawn.inverted = Some(inverted.rect);
    inverted.hint(tr!("tree-invert.hint"));
    carbon::checkbox(ui, &mut f.sort_by_name, tr!("tree-sort"));
    ui.add_space(4.0);
    let reset = Button::ghost(tr!("tree-reset")).size(Size::Xs);
    let changed = *f != Filters::default() || !*aliases;
    if ui.add_enabled(changed, reset).clicked() {
        *f = Filters::default();
        *aliases = true;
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

/// Draw one of the rows. It may have been clicked `twice` though it was not under the pointer any
/// more: see [`Adds::twice`].
fn draw_row(ui: &mut Ui, app: &mut App, row: &Row, rect: Rect, twice: bool) {
    let id = match row.is() {
        Some(RowOf::Source(of)) => row_id(of),
        Some(RowOf::Named(node)) => egui::Id::unique(("tree row", node)),
        None => ui.next_auto_id(),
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
        Row::Series { key, depth, hits, by_file } => {
            series_row(ui, app, rect, (&response, twice), *key, *depth, hits, *by_file)
        }
        Row::Named { called, node, depth, below, open } => {
            let clicks = (&response, twice);
            inverted::named_row(ui, app, rect, clicks, *called, *node, *depth, below, *open)
        }
        Row::Empty { searching, .. } => {
            let text = if *searching { tr!("tree-nothing-found") } else { tr!("tree-file-empty") };
            ui.painter().text(
                egui::pos2(after(icon_rect(rect, 0)), rect.center().y),
                Align2::LEFT_CENTER,
                text,
                carbon::sans(carbon::LABEL),
                carbon::of(ui).text_helper,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn file_row(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    (response, twice): (&egui::Response, bool),
    id: FileId,
    shown: usize,
    total: usize,
    open: bool,
) {
    let badge_rect = icon_rect(rect, 0);
    app.tree.drawn.files.push((id, badge_rect));
    let Some(file) = app.file(id) else { return };
    let t = carbon::of(ui);
    let selected = app.selection == Selection::File(id);
    let lit = response.hovered() || app.tree.lit == Some(MadeOf::File(id).into());
    row_background(ui, rect, selected, lit);
    let h = rect.height();
    let arrow_rect = arrow_rect(badge_rect, rect);
    let x = after(badge_rect);

    // Right side, from the right edge in.
    let mut right = rect.right();
    let close_rect =
        Rect::from_min_max(egui::pos2(right - h, rect.top()), egui::pos2(right, rect.bottom()));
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
        Status::Failed(_) => ("failed".to_owned(), t.text_error),
        Status::Ready if app.tree.searching() => (format!("{shown}/{total}"), t.text_secondary),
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

    // The name, cut in the middle to fit what is left.
    let name = app.name_of(file);
    let room = (right - x).max(10.0);
    let font = carbon::semibold(carbon::BODY);
    // While searching, a file with nothing found steps back.
    let ink = match shown == 0 && app.tree.searching() {
        true => t.text_disabled,
        false if app.on_kpis() && app.has_kpis(MadeOf::File(id)) => ScriptKind::Kpi.colour(t),
        false => t.text_primary,
    };
    let job = name.fitted(ui.ctx(), &font, room).job(&font, ink);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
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
    if has_children && arrow(ui, arrow_rect, open, ui.scope_id().with(("file arrow", id))) {
        app.tree.toggle(Node::File(id), open);
        return;
    }
    if twice && has_children {
        app.tree.toggle(Node::File(id), open);
    } else if response.clicked() {
        app.act(Action::Select(Selection::File(id)));
    }
    row_menu(app, response, MadeOf::File(id), false);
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
    let lit = response.hovered() || app.tree.lit == Some(MadeOf::Group(file, group).into());
    row_background(ui, rect, selected, lit);
    // Without an icon, its name begins where that would be.
    let icon_rect = icon_rect(rect, depth);
    let arrow_rect = arrow_rect(icon_rect, rect);
    let mut x = icon_rect.left();
    if let Some(icon) = group_icon(g.kind) {
        carbon::paint_icon(ui.painter(), icon_rect, icon, t.icon_secondary);
        app.tree.drawn.groups.push((file, group, icon_rect));
        x = after(icon_rect);
    }
    let right = count_of(ui, rect, shown);
    let room = (right - x - 8.0).max(10.0);
    // One with KPIs in the tables stands out where those are.
    let of = MadeOf::Group(file, group);
    let has_kpis = app.on_kpis() && app.has_kpis(of);
    let (font, ink) = name_look(t, has_kpis, t.text_primary);
    let name = fitted(ui, &g.name, &font, room);
    let at = egui::pos2(x, rect.center().y);
    ui.painter().text(at, Align2::LEFT_CENTER, name, font, ink);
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
        app.act(Action::Select(Selection::Group(file, group)));
    }
    row_menu(app, response, of, false);
    if let Some(c) = &g.comment {
        response.clone().hint(c);
    }
}

fn group_icon(kind: GroupKind) -> Option<Icon> {
    match kind {
        GroupKind::Bus => Some(Icon::ArrowsHorizontal),
        GroupKind::Message => Some(Icon::Email),
        GroupKind::Channels | GroupKind::Folder => None,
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

#[allow(clippy::too_many_arguments)]
fn series_row(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    (response, twice): (&egui::Response, bool),
    key: SeriesKey,
    depth: usize,
    hits: &[Range<usize>],
    by_file: bool,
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
    let selected = app.selection == Selection::Series(key);
    let lit = response.hovered() || app.tree.lit == Some(MadeOf::Series(key).into());
    row_background(ui, rect, selected, lit);
    let toggle = || match marks {
        true => Action::ShowHighlights(key.file, !plotted),
        false => Action::Toggle(key),
    };

    // The tick box: Carbon's checkbox, below the icon of what the series is in.
    let box_rect = icon_rect(rect, depth.saturating_sub(1));
    if !kpis {
        let tick = ui.interact(
            box_rect.expand(4.0),
            ui.scope_id().with(("tick", key.file, key.series.0)),
            if plottable { Sense::click() } else { Sense::hover() },
        );
        if tick.hovered() && plottable {
            ui.painter().rect_filled(box_rect.expand(4.0), 0.0, t.background_hover);
        }
        carbon::paint_checkbox(ui.painter(), t, box_rect, plotted, plottable);
        let tick = if marks {
            tick.hint(if plotted {
                tr!("tree-highlights-hide")
            } else {
                tr!("tree-highlights-show")
            })
        } else if plottable {
            tick.hint(if plotted { tr!("tree-unplot") } else { tr!("tree-plot") })
        } else if kind == ScriptKind::Kpi {
            tick.hint(tr!("tree-kpis-elsewhere"))
        } else if numbers {
            tick.hint(tr!("tree-analysis-elsewhere"))
        } else {
            tick.hint(tr!("tree-cannot-plot", kind = s.dtype.to_string()))
        };
        if tick.clicked() {
            app.act(toggle());
        }
    }
    let mut x = if kpis { box_rect.left() } else { after(box_rect) };

    // The colour it is drawn in, while it is: in its plot, or on the map alone.
    let on_map = !plotted && !app.on_a_page() && app.geo.on_map().contains(&key);
    let row = app.result(key.file).filter(|_| kpis && kind == ScriptKind::Kpi);
    if let Some(colours) = row.map(|d| app.row_colours(d)) {
        // That of its row.
        let at = egui::pos2(x + 4.0, rect.center().y);
        ui.painter().circle_filled(at, 4.0, colours[usize::from(app.dark)]);
        x += 8.0 + 8.0;
    } else if !kpis && (plotted || on_map) {
        if let Some(swatch) = if on_map { app.map_swatch(key) } else { app.swatch(key) } {
            swatch.dot(ui.painter(), egui::pos2(x + 4.0, rect.center().y), 4.0);
        }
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

    // The name with what the search matched highlighted, then the unit. What a script made is
    // called after the script here, its source being the row above, unless it was put elsewhere.
    let (name, ink) = match &made {
        Some((label, ..)) => (label.as_str(), kind.colour(t)),
        None => (s.name.as_str(), t.text_primary),
    };
    let (font, ink) = name_look(t, has_kpis, ink);
    // There it is called after that as well, and what made it is in its colour.
    let elsewhere = made.is_some() && !by_file && app.tree.elsewhere.contains(&key.file);
    let name = match elsewhere {
        _ if by_file => app.named_by_file(key),
        true => app.series_name(key).without_ai(),
        false => Name::after(app.aliases.of(Named::Series(key)), name),
    };
    let text_colour = if numbers { ink } else { t.text_disabled };
    app.post.last.names.push((key, egui::pos2(x, rect.center().y), text_colour));
    // The unit shown is the one in force: the file's, or the one assigned to it here. It stays
    // whole, and the name is cut to what it leaves, unless it is so long that it would take
    // more than half of the row.
    let room = (right - x).max(10.0);
    // Highlights have none, and neither have KPIs: how many there are stands there.
    let result = app.result(key.file).filter(|d| d.handle.is_some());
    let unit = match result {
        Some(d) if marks => d.highlights().len().to_string(),
        Some(d) if kind == ScriptKind::Kpi => d.kpis().map_or(0, |all| all.len()).to_string(),
        _ => units::shown(app.unit_of(key).label()),
    };
    let (unit, unit_w) = match unit.as_str() {
        "" => (unit, 0.0),
        _ => {
            let font = carbon::sans(carbon::LABEL);
            let unit = fitted(ui, &unit, &font, (room - UNIT_GAP) / 2.0);
            let galley = ui.painter().layout_no_wrap(unit.clone(), font, text_colour);
            (unit, UNIT_GAP + galley.size().x.ceil())
        }
    };
    let (name, hits) = name.fitted_marked(ui.ctx(), hits, &font, (room - unit_w).max(10.0));
    let mark = |found: &mut TextFormat| (found.color, found.background) = (ink, t.highlight);
    let mut job = match elsewhere && !has_kpis {
        true => {
            let format = TextFormat::simple(font, t.text_primary);
            name.marked_on(&hits, format, t.background, mark)
        }
        false => name.marked(&hits, TextFormat::simple(font, text_colour), mark),
    };
    if !unit.is_empty() {
        let format = TextFormat::simple(carbon::sans(carbon::LABEL), t.text_secondary);
        job.append(&unit, UNIT_GAP, format);
    }
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    app.tree.drawn.series.push((key, box_rect, galley.text().to_owned()));
    ui.painter().galley(
        egui::pos2(x, rect.center().y - galley.size().y / 2.0),
        galley,
        text_colour,
    );

    if twice && plottable {
        app.act(toggle());
    } else if response.clicked() {
        app.act(Action::Select(Selection::Series(key)));
    }
    if response.drag_started() {
        // To where it can be in the tab that is open; and what a script made anywhere in the tree.
        let onto_page = (plottable && !marks) || (kpis && kind == ScriptKind::Kpi);
        let (what, label) = (Dragged::Series(key), app.legend(key));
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
    row_menu(app, response, key.into(), by_file);
    if !response.dragged() {
        let unit = units::shown(app.unit_of(key).label());
        let failure = made.and_then(|(_, _, _, failure)| failure);
        let name = app.series_name(key);
        response.clone().hint_ui(|ui| {
            series_tooltip(ui, &ds, s, &name, unclear, &unit, failure.as_ref());
        });
    }
}

/// The menu a right click on a row opens: the alias of a file or a series, what scripts can make of
/// it, and what puts a series on the map, or takes it off that, where there is one to see. Of a file or
/// a group first what ticks all that is in it; and of a series that is called `by_file` what leads to
/// that, which has no row of its own then.
fn row_menu(app: &mut App, response: &egui::Response, source: MadeOf, by_file: bool) {
    let named = match source {
        MadeOf::Series(key) => Some(Named::Series(key)),
        MadeOf::File(file) => Some(Named::File(file)),
        MadeOf::Group(..) => None,
    };
    let (derives, has_kpis) = (app.can_process(source), app.has_kpis(source));
    let menu = carbon::context_menu(response);
    menu.id(egui::Id::unique(("alias menu", source))).show(|ui| {
        if named.is_none_or(|of| matches!(of, Named::File(_))) {
            let below = listed_in(app, source);
            select_item(ui, app, below.into_iter());
        }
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
        let (id, attached) = (d.id, d.attached());
        carbon::menu_divider(ui);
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
    name: &Name,
    unclear: bool,
    unit: &str,
    failure: Option<&post::Failure>,
) {
    let t = carbon::of(ui);
    ui.label(name.job_on(&carbon::semibold(carbon::BODY), t.text_primary, t.layer_01));
    let mut path = Vec::new();
    let mut g = s.group;
    while let Some(id) = g {
        let Some(group) = ds.group(id) else { break };
        path.push(group.name.clone());
        g = group.parent;
    }
    path.reverse();
    if !path.is_empty() {
        ui.label(carbon::key(ui, path.join(" › ")));
    }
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
