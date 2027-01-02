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

use egui::text::TextFormat;
use egui::{Align2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2};
use tsmodel::{Dataset, GroupId, GroupKind, SeriesId, SeriesInfo, Unit};

use crate::app::{Action, App, Selection, SeriesData};
use crate::carbon::{self, Button, Hint, Icon, Size};
use crate::channels::{
    self, ChannelRecord, Dimension, Layout, SearchScope, ValueFilter, ViewSpec, COLOR_PALETTE,
};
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

pub mod browser;
pub mod suggest;

/// What of a result's name to highlight; None for one that did not match and is listed for what
/// was made from it, which did.
type Marks = Option<Vec<Range<usize>>>;

/// A series to list.
#[derive(Clone, Copy)]
struct Hit {
    series: SeriesId,
    /// Not so where it is listed for what was made from it.
    matched: bool,
}

type Hits = Vec<Hit>;

/// The results to list under each series, a file's or another result, and under groups and files.
type Made = HashMap<MadeOf, Vec<(SeriesKey, Marks)>>;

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
        hits: Vec<Range<usize>>,
        /// Whether its file's name is in its row: a result listed where its source is not.
        by_file: bool,
        /// Under Channel/File: the leaf is the file of this series.
        as_file: bool,
    },

    /// A group of the channel browser: a file, a name or a unit.
    Dim {
        dimension: Dimension,
        name: String,
        depth: usize,
        shown: usize,
        open: bool,
        file: Option<FileId>,
        id: String,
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
    /// How the channel browser looks at the files.
    pub view: ViewSpec,
    /// Channels chosen together; the focus is [`App::selection`].
    pub chosen: HashSet<SeriesKey>,
    /// The series a drag from the list is carrying, in list order.
    pub drag_keys: Vec<SeriesKey>,
    /// Where a range selection began.
    pub anchor: Option<SeriesKey>,
    /// Tab values of the current dimension.
    pub tabs: Vec<String>,
    /// Groups the user opened or closed, by [`channels::list::group_id`].
    pub open_groups: HashSet<String>,
    /// The group node that is marked, by [`channels::list::group_id`].
    pub marked_group: Option<String>,
    /// The last channel tree, so a node can open every group under it.
    browser_nodes: Vec<channels::list::ChannelNode>,
    /// The groups that were opened by themselves or left closed already: from then on that is up
    /// to the user.
    seen_groups: HashSet<String>,
    /// Ask the next frame to focus the search.
    pub find_search: bool,
    /// What the user opened or closed by hand; forgotten when the search changes, so the
    /// automatic rule applies again.
    expanded: HashMap<Node, bool>,
    expanded_version: u64,
    built_for: Option<u64>,
    last_grouping: Option<(Layout, Vec<Dimension>)>,
    last_query: Option<(String, Filters)>,
    last_narrowing: Option<(SearchScope, ValueFilter, Vec<String>)>,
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
    /// What was clicked twice, where the first click has moved it: see [`Adds::twice`].
    twice: Option<MadeOf>,
    drawn_wide: Option<f32>,
    seen: Seen,
    /// What the pointer is on, or on what can be added to it.
    lit: Option<MadeOf>,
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
    pub files: Vec<(FileId, Rect)>,
    pub groups: Vec<(FileId, GroupId, Rect)>,
    pub series: Vec<(SeriesKey, Rect, String)>,
    /// The AI labels before the names of what an AI had a part in.
    pub ai: Vec<(SeriesKey, Rect)>,
    /// All of the row of each file, group and series.
    pub rows: Vec<(MadeOf, Rect)>,
    /// In the KPIs tab the × that removes the KPIs of a series or a group.
    pub kpis: Vec<(MadeOf, Rect)>,
    /// Dimension nodes in sight: the group id and the whole row.
    pub dims: Vec<(String, Rect)>,
    /// The button that closes every group.
    pub collapse_all: Option<Rect>,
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
        self.expanded.insert(node, !open);
        self.expanded_version += 1;
    }

    /// Whether the user's search or filters narrow the list.
    pub fn searching(&self) -> bool {
        !Pattern::new(&self.search, false).is_empty()
            || self.filters.narrows()
            || !self.view.filter.is_empty()
            || !self.view.tab_selection.is_empty()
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
        let query = (self.search.clone(), self.filters.clone());
        if self.last_query.as_ref() != Some(&query) {
            self.expanded.clear();
            self.open_groups.clear();
            self.marked_group = None;
            self.seen_groups.clear();
            self.last_query = Some(query);
        }
        // What is found may be few now, and is opened then; what is open stays so.
        let view = &self.view;
        let narrowing = (view.search, view.filter.clone(), view.tab_selection.clone());
        if self.last_narrowing.as_ref() != Some(&narrowing) {
            self.seen_groups.clear();
            self.last_narrowing = Some(narrowing);
        }
        let grouping = (self.view.layout, self.view.tree_group_by());
        if self.last_grouping.as_ref() != Some(&grouping) {
            self.open_groups.clear();
            self.marked_group = None;
            self.seen_groups.clear();
            self.last_grouping = Some(grouping);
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
        self.view.hash(&mut h);
        let mut opened: Vec<_> = self.open_groups.iter().cloned().collect();
        opened.sort();
        opened.hash(&mut h);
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
        if self.built_for == Some(key) {
            return;
        }
        self.built_for = Some(key);
        if self.units_for != units_for {
            self.units_for = units_for;
            self.units = count_units(app_files, results, assigned);
        }
        self.build_browser(app_files, results, plotted, assigned, aliases, by_alias);
    }

    fn build_browser(
        &mut self,
        files: &[OpenFile],
        results: &[Derived],
        plotted: &[SeriesKey],
        assigned: &HashMap<SeriesKey, Unit>,
        aliases: &Aliases,
        by_alias: bool,
    ) {
        let pattern = Pattern::new(&self.search, self.filters.case_sensitive);
        let empty_unit = tr!("tree-no-unit");
        let f = &self.filters;
        let within = Within::of(f, files);
        let mut records = Vec::new();
        for (file_order, file) in files.iter().enumerate() {
            if f.file.is_some_and(|id| id != file.id) {
                continue;
            }
            let Some(ds) = &file.dataset else { continue };
            for (channel_order, s) in ds.series.iter().enumerate() {
                let key = SeriesKey { file: file.id, series: s.id };
                if within.as_ref().is_some_and(|w| file.id != w.file || !w.holds(s)) {
                    continue;
                }
                let unit = assigned.get(&key).unwrap_or(&s.unit);
                if !passes(f, ds, s, key, unit, plotted, true) {
                    continue;
                }
                let unit_text = unit_text(unit);
                records.push(ChannelRecord {
                    key,
                    file_order,
                    channel_order,
                    file_name: file.name(),
                    file_alias: aliases.of(Named::File(file.id)).map(str::to_owned),
                    raw_name: s.name.clone(),
                    alias: aliases.of(Named::Series(key)).map(str::to_owned),
                    comment: s.comment.clone(),
                    unit: ChannelRecord::unit_label(unit_text, empty_unit),
                    unit_ucum: unit.ucum.clone(),
                });
            }
        }
        let mut before_tab =
            channels::list::collect_records(records, &self.view, &pattern, by_alias, false);
        // A result that matches keeps the series it was made from, matching or not.
        if !pattern.is_empty() {
            for d in results {
                let s = &d.dataset.series[0];
                let alias = aliases.of(Named::Series(d.key()));
                let found = pattern.matches(&s.name)
                    || alias.filter(|_| by_alias).is_some_and(|a| pattern.matches(a))
                    || pattern.matches(&listed_as(d, &HashSet::new()));
                if !found {
                    continue;
                }
                if let Some(source) = d.source.series() {
                    if before_tab.iter().any(|r| r.key == source) {
                        continue;
                    }
                    if let Some(file) = files.iter().find(|f| f.id == source.file) {
                        if let Some(s) =
                            file.dataset.as_ref().and_then(|ds| ds.series(source.series))
                        {
                            let unit = assigned.get(&source).unwrap_or(&s.unit);
                            before_tab.push(ChannelRecord {
                                key: source,
                                file_order: files.iter().position(|f| f.id == file.id).unwrap_or(0),
                                channel_order: 0,
                                file_name: file.name(),
                                file_alias: aliases.of(Named::File(file.id)).map(str::to_owned),
                                raw_name: s.name.clone(),
                                alias: aliases.of(Named::Series(source)).map(str::to_owned),
                                comment: s.comment.clone(),
                                unit: ChannelRecord::unit_label(unit_text(unit), empty_unit),
                                unit_ucum: unit.ucum.clone(),
                            });
                        }
                    }
                }
            }
        }
        self.tabs = channels::list::visible_tabs(&before_tab, &self.view);
        self.view.prune_tab_selection(&self.tabs);
        let records: Vec<_> = before_tab.into_iter().filter(|r| self.view.accepts_tab(r)).collect();
        self.matches = records.len();
        self.selectable = records
            .iter()
            .filter(|r| {
                files
                    .iter()
                    .find(|f| f.id == r.key.file)
                    .and_then(|f| f.dataset.as_ref())
                    .and_then(|d| d.series(r.key.series))
                    .is_some_and(|s| s.dtype.is_plottable() && !s.is_master)
            })
            .map(|r| r.key)
            .collect();
        let visible: HashSet<SeriesKey> = records.iter().map(|r| r.key).collect();
        let made_here: HashSet<FileId> = results.iter().map(|d| d.id).collect();
        self.chosen.retain(|key| visible.contains(key) || made_here.contains(&key.file));
        self.matched = records.iter().map(|r| r.key).collect();
        self.listed.clear();

        let mut tree = channels::list::visible_tree_in(&records, &self.view, files.len());
        if self.view.tree_group_by().first() == Some(&Dimension::File) {
            for file in files {
                if tree.iter().any(|n| n.row.file == Some(file.id)) {
                    continue;
                }

                tree.push(channels::list::ChannelNode {
                    row: channels::list::ChannelRow {
                        is_group: true,
                        key: None,
                        file: Some(file.id),
                        raw_name: file.name(),
                        unit: String::new(),
                        file_short_name: file.name(),
                        show_file: false,
                        depth: 0,
                        color: None,
                        file_value: file.name(),
                        channel_value: String::new(),
                        unit_value: String::new(),
                        dimension: Some(Dimension::File),
                        group_key: channels::list::file_root_id(file.id),
                    },
                    children: Vec::new(),
                });
            }
        }
        if self.view.layout == Layout::Tree {
            let (searching, matches) = (self.searching(), self.matches);
            let (open, seen) = (&mut self.open_groups, &mut self.seen_groups);
            AutoOpen { files, searching, matches, open, seen }.groups(&tree, true);
        }
        let mut open = self.open_groups.clone();
        if self.view.layout == Layout::Tree {
            for file in files {
                let id = channels::list::file_root_id(file.id);
                match self.expanded.get(&Node::File(file.id)) {
                    Some(true) => {
                        open.insert(id);
                    }
                    Some(false) => {
                        open.remove(&id);
                    }
                    None => {}
                }
            }
        }
        let flat = channels::list::flatten_nodes(&tree, self.view.layout, &open);
        self.browser_nodes = tree;
        self.fill_suggestions(files, &records, aliases, by_alias, &pattern);

        let places = Places::of(files, results);
        let mut made = Made::new();
        let of_files: HashSet<MadeOf> = results.iter().filter_map(|d| places.under(d.id)).collect();
        let mut marks: HashMap<FileId, Marks> = HashMap::new();
        for d in results {
            marks.insert(d.id, Some(Vec::new()));
        }
        for of in of_files.into_iter().filter(|of| places.under(of.file()).is_none()) {
            keep(&mut made, results, &places, &mut marks, of);
        }
        self.elsewhere =
            results.iter().filter(|d| places.under(d.id) != Some(d.source)).map(|d| d.id).collect();

        let group_by = self.view.tree_group_by();
        let grouped_by_file = group_by.first() == Some(&Dimension::File);
        // What was made of a file or a group is under that, where the list has it.
        let places = &places;
        let of_a_file = |file: Option<FileId>| {
            results.iter().filter(move |d| {
                let under = places.under(d.id).filter(|of| of.series().is_none());
                under.is_some_and(|of| file.is_none_or(|id| id == of.file()))
            })
        };
        let mut rows = Vec::new();
        if !grouped_by_file {
            let limit = self.filters.file.or(self.filters.group.map(|(file, _)| file));
            for d in of_a_file(limit) {
                let name = &d.dataset.series[0].name;
                if pattern.is_empty() || pattern.matches(name) || pattern.matches(&d.label()) {
                    let hits = pattern.find(name).filter(|_| !pattern.is_empty());
                    let (key, hits) = (d.key(), hits.unwrap_or_default());
                    rows.push(Row::Series { key, depth: 0, hits, by_file: true, as_file: false });
                    push_made(&mut rows, &made, key, 1);
                }
            }
        }
        for row in flat {
            if row.is_group {
                let id = channels::list::group_id(&row);
                let open = self.view.layout == Layout::List || self.open_groups.contains(&id);
                if row.dimension == Some(Dimension::File) && row.depth == 0 {
                    if let Some(file) = row.file {
                        let total = files
                            .iter()
                            .find(|f| f.id == file)
                            .and_then(|f| f.dataset.as_ref())
                            .map_or(0, |d| d.series.len());
                        let shown = records.iter().filter(|r| r.key.file == file).count();
                        // A list has nothing closed: what the tree has closed waits there.
                        let closed = self.expanded.get(&Node::File(file)).copied();
                        let open = match self.view.layout {
                            Layout::List => true,
                            Layout::Tree => closed.unwrap_or(open),
                        };
                        rows.push(Row::File { file, shown, total, open });
                        if open && (self.filters.flat || group_by.len() > 1) {
                            for key in of_a_file(Some(file)).map(Derived::key) {
                                let (hits, by_file, as_file) = (Vec::new(), false, false);
                                rows.push(Row::Series { key, depth: 1, hits, by_file, as_file });
                                push_made(&mut rows, &made, key, 2);
                            }
                        }
                        continue;
                    }
                }
                rows.push(Row::Dim {
                    dimension: row.dimension.unwrap_or(Dimension::Channel),
                    name: row.raw_name,
                    depth: row.depth,
                    shown: 0,
                    open,
                    file: row.file,
                    id,
                });
                continue;
            }
            let Some(key) = row.key else { continue };
            let hits = if pattern.is_empty() {
                Vec::new()
            } else {
                pattern.find(&row.raw_name).unwrap_or_default()
            };
            rows.push(Row::Series {
                key,
                depth: row.depth,
                hits,
                by_file: row.show_file,
                as_file: row.dimension == Some(Dimension::File),
            });
            push_made(&mut rows, &made, key, row.depth + 1);
        }
        if rows.is_empty() && !files.is_empty() {
            rows.push(Row::Empty { file: files[0].id, searching: self.searching() });
        }
        if grouped_by_file && !self.filters.flat {
            rows = self.nest_file_groups(rows, files, results, aliases, by_alias, &pattern);
        }
        self.listed = rows
            .iter()
            .filter_map(|row| match row {
                Row::Series { key, .. } => Some(*key),
                _ => None,
            })
            .collect();
        self.rows = rows;
    }

    fn fill_suggestions(
        &mut self,
        files: &[OpenFile],
        records: &[ChannelRecord],
        aliases: &Aliases,
        by_alias: bool,
        pattern: &Pattern,
    ) {
        if pattern.is_empty() {
            self.suggest.list.clear();
            return;
        }
        use crate::typeahead::Kind;
        let scope = self.view.search;
        // With none of the three chosen the text is sought in all of them, and so is what
        // it could be.
        let everywhere = !(scope.channel || scope.file || scope.unit);
        let units = |records: &[ChannelRecord]| -> Vec<suggest::Suggestion> {
            let mut found = suggest::Found::<()>::default();
            for record in records {
                found.offer(pattern, &record.unit, || (), |_| {});
            }
            let named = |(_, name, ()): (_, String, ())| {
                let marks = pattern.find(&name)?;
                let (kind, does) = (Kind::Unit, suggest::Does::Search(name.clone()));
                Some(suggest::Suggestion {
                    kind,
                    name: crate::names::Name::plain(&name),
                    marks,
                    does,
                })
            };
            found.kept.into_iter().filter_map(named).collect()
        };
        if scope.unit {
            self.suggest.list = units(records);
            return;
        }
        let mut matching = suggest::Matches::default();
        if scope.channel || everywhere {
            for record in records {
                let alias = record.alias.as_deref().filter(|_| by_alias);
                matching.offer(pattern, alias, &record.raw_name);
            }
        }
        let listed: Vec<&OpenFile> = files.iter().collect();
        let aliases = by_alias.then_some(aliases);
        let mut list = matching.best(pattern, &self.search, &listed, None, aliases);
        list.retain(|s| match s.kind {
            Kind::File => scope.file || everywhere,
            Kind::Series | Kind::Alias => scope.channel || everywhere,
            _ => false,
        });
        if everywhere {
            // Some of the units too, in the room the others leave or give up.
            let mut units = units(records);
            units.truncate(UNITS_AMONG_ALL.max(suggest::MOST.saturating_sub(list.len())));
            list.truncate(suggest::MOST - units.len().min(suggest::MOST));
            list.extend(units);
        }
        self.suggest.list = list;
    }
    fn nest_file_groups(
        &self,
        rows: Vec<Row>,
        files: &[OpenFile],
        results: &[Derived],
        aliases: &Aliases,
        by_alias: bool,
        pattern: &Pattern,
    ) -> Vec<Row> {
        let places = Places::of(files, results);
        let mut made = Made::new();
        let of_files: HashSet<MadeOf> = results.iter().filter_map(|d| places.under(d.id)).collect();
        let mut marks: HashMap<FileId, Marks> = HashMap::new();
        for d in results {
            marks.insert(d.id, Some(Vec::new()));
        }
        for of in of_files.into_iter().filter(|of| places.under(of.file()).is_none()) {
            keep(&mut made, results, &places, &mut marks, of);
        }
        let mut out = Vec::new();
        let mut i = 0;
        while i < rows.len() {
            let Row::File { file, open, .. } = rows[i] else {
                out.push(rows[i].clone());
                i += 1;
                continue;
            };
            out.push(rows[i].clone());
            i += 1;
            if !open {
                while i < rows.len()
                    && !matches!(rows[i], Row::File { .. } | Row::Dim { depth: 0, .. })
                {
                    i += 1;
                }
                continue;
            }
            let keep_browser = self.view.tree_group_by().len() > 1;
            let mut hits = Vec::new();
            let mut under = Vec::new();
            while i < rows.len() && !matches!(rows[i], Row::File { .. }) {
                if keep_browser {
                    under.push(rows[i].clone());
                    i += 1;
                    continue;
                }
                match &rows[i] {
                    Row::Series { key, hits: marks, .. } if key.file == file => {
                        if results.iter().any(|d| d.id == key.file) {
                            under.push(rows[i].clone());
                        } else {
                            let matched = !marks.is_empty() || pattern.is_empty();
                            hits.push(Hit { series: key.series, matched });
                        }
                    }
                    other => under.push(other.clone()),
                }
                i += 1;
            }
            let Some(ds) = files.iter().find(|f| f.id == file).and_then(|f| f.dataset.as_ref())
            else {
                out.extend(under);
                continue;
            };
            // File then unit, or file then channel: keep the nested groups and their channels.
            if keep_browser {
                out.extend(under);
                continue;
            }
            if ds.groups.is_empty() {
                let list = Listing { ds, file, made: &made, pattern, aliases, by_alias };
                list.results(&mut out, 1, MadeOf::File(file));
                list.series(&mut out, 1, hits);
                continue;
            }
            let list = Listing { ds, file, made: &made, pattern, aliases, by_alias };
            list.results(&mut out, 1, MadeOf::File(file));
            let mut kept: HashSet<GroupId> = HashSet::new();
            for of in made.keys() {
                if let MadeOf::Group(id, group) = of {
                    let above = |g: &GroupId| ds.group(*g).and_then(|g| g.parent);
                    let ways = std::iter::successors(Some(*group).filter(|_| *id == file), above);
                    kept.extend(ways.take(ds.groups.len()));
                }
            }
            let searching = self.searching();
            let auto_open = self.matches < AUTO_OPEN_BELOW;
            self.group_rows(&mut out, &list, hits, &kept, [searching, auto_open]);
        }
        out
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
            let open = state.view.layout == Layout::List
                || state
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

/// How many units are suggested at the least where a search looks everywhere, if that many match.
const UNITS_AMONG_ALL: usize = 3;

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
            rows.push(Row::Series { key, depth, hits, by_file: false, as_file: false });
            self.results(rows, depth + 1, key.into());
        }
    }

    /// The rows of what was made from something, each with what was made from that below it.
    fn results(&self, rows: &mut Vec<Row>, depth: usize, of: MadeOf) {
        for (key, marks) in self.made.get(&of).map(Vec::as_slice).unwrap_or_default() {
            let hits = marks.clone().unwrap_or_default();
            rows.push(Row::Series { key: *key, depth, hits, by_file: false, as_file: false });
            self.results(rows, depth + 1, (*key).into());
        }
    }
}

/// The rows of what was made from `key`, each with what was made from that below it.
fn push_made(rows: &mut Vec<Row>, made: &Made, key: SeriesKey, depth: usize) {
    for (key, marks) in made.get(&key.into()).map(Vec::as_slice).unwrap_or_default() {
        let (key, hits) = (*key, marks.clone().unwrap_or_default());
        rows.push(Row::Series { key, depth, hits, by_file: false, as_file: false });
        push_made(rows, made, key, depth + 1);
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

/// Side of a channel / file / unit switch: 80 % of the search field.
pub(super) const SEARCH_ICON: f32 = carbon::HEAD_H * 0.8;
/// Width of the channel / file / unit switches at the right of the search.
const SEARCH_TOOLS: f32 = SEARCH_ICON * 3.0 + 2.0 * 2.0 + 22.0;

pub fn show(ui: &mut Ui, app: &mut App) {
    ui.set_max_width(ui.available_width());
    ui.set_min_width(0.0);
    app.tree.drawn = Drawn::default();
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
        app.tree.find_search = true;
    }
    browser::file_bar(ui, app);
    let (head, keys) = search_field(ui, app);
    browser::search_tools(ui, app, head);
    suggest::limits(ui, app);
    browser::layout_row(ui, app);
    browser::dim_picks(ui, app);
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
    browser::tabs(ui, app);
    browser::chips(ui, app);
    suggest::menu(ui, app, head, keys);
    enter_plots(ui, app);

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

fn toggle_file_group(app: &mut App, id: FileId, open: bool) {
    app.tree.toggle(Node::File(id), open);
    let key = channels::list::file_root_id(id);
    if open {
        app.tree.open_groups.remove(&key);
    } else {
        app.tree.open_groups.insert(key);
    }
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
        if let (Some(from), Some(a), Some(b)) = (
            anchor,
            visible.iter().position(|k| Some(*k) == anchor),
            visible.iter().position(|k| *k == key),
        ) {
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            if !add {
                app.tree.chosen.clear();
            }
            app.tree.chosen.extend(visible[lo..=hi].iter().copied());
            let _ = from;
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

fn plot_chosen(app: &mut App, mode: Option<crate::layout::GroupMode>) {
    plot_these(app, chosen_or_focus(app), mode);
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

pub(crate) fn plot_chosen_by(app: &mut App, dimension: Dimension) {
    plot_these_by(app, chosen_or_focus(app), dimension);
}

fn plot_these_by(app: &mut App, mut keys: Vec<SeriesKey>, dimension: Dimension) {
    keys.retain(|k| app.fits_tab(*k));
    if keys.is_empty() {
        return;
    }
    take_chosen(app, keys.clone(), false);

    let mut groups: HashMap<String, Vec<SeriesKey>> = HashMap::new();
    let mut order = Vec::new();
    for key in keys {
        let Some(info) = app.info(key) else { continue };
        let value = match dimension {
            Dimension::Unit => app.unit_of(key).label().to_owned(),
            Dimension::Channel => info.name.clone(),
            Dimension::File => app.file(key.file).map(OpenFile::name).unwrap_or_default(),
        };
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

fn browser_rgb(app: &App, key: SeriesKey) -> Option<u32> {
    if app.tree.view.color_by.is_empty() {
        return None;
    }
    let info = app.info(key)?;
    let file_name = app.file(key.file).map(OpenFile::name).unwrap_or_default();
    let unit = ChannelRecord::unit_label(unit_text(&app.unit_of(key)), tr!("tree-no-unit"));
    let record = ChannelRecord {
        key,
        file_order: 0,
        channel_order: 0,
        file_name,
        file_alias: app.aliases.of(Named::File(key.file)).map(str::to_owned),
        raw_name: info.name.clone(),
        alias: None,
        comment: None,
        unit,
        unit_ucum: app.unit_of(key).ucum.clone(),
    };
    Some(
        COLOR_PALETTE
            [channels::color_index(&channels::color_key(&record, &app.tree.view.color_by))],
    )
}

fn group_rgb(app: &App, dimension: Dimension, name: &str) -> Option<u32> {
    app.tree.view.color_by.contains(&dimension).then(|| COLOR_PALETTE[channels::color_index(name)])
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

fn plot_same_name(app: &mut App) {
    plot_same_name_of(app, chosen_or_focus(app));
}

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
/// the plots had no room left. Where it is, and the keys for what it suggests.
fn search_field(ui: &mut Ui, app: &mut App) -> (Rect, suggest::Keys) {
    let row = ui.available_rect_before_wrap();
    let head = Rect::from_min_size(row.min, Vec2::new(row.width(), carbon::HEAD_H));
    app.tree.drawn.head = Some(head);
    let wide = head.expand2(Vec2::new(MARGIN, 0.0));
    let field = wide.with_max_x(wide.right() - SEARCH_TOOLS);
    let mut ui_head = ui.new_child(UiBuilder::new().max_rect(field));
    let keys = suggest::field(&mut ui_head, app, carbon::HEAD_H);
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
    ui.add_space(4.0);
    let reset = Button::ghost(tr!("tree-reset")).size(Size::Xs);
    let changed = *f != Filters::default() || !*aliases;
    if ui.add_enabled(changed, reset).clicked() {
        *f = Filters::default();
        *aliases = true;
        app.tree.view.filter.clear();
        app.tree.view.tab_selection.clear();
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

fn collect_group_ids(nodes: &[channels::list::ChannelNode], open: &mut HashSet<String>) {
    for node in nodes {
        if node.row.is_group {
            open.insert(channels::list::group_id(&node.row));
            collect_group_ids(&node.children, open);
        }
    }
}

fn count_leaves(node: &channels::list::ChannelNode) -> usize {
    if !node.row.is_group {
        return 1;
    }
    node.children.iter().map(count_leaves).sum()
}

/// Opens the groups that are new in the tree and show little enough, each once: what the user
/// closes stays closed.
struct AutoOpen<'a> {
    files: &'a [OpenFile],
    searching: bool,
    matches: usize,
    open: &'a mut HashSet<String>,
    seen: &'a mut HashSet<String>,
}

impl AutoOpen<'_> {
    fn groups(&mut self, nodes: &[channels::list::ChannelNode], above: bool) {
        for node in nodes.iter().filter(|node| node.row.is_group) {
            let file = node.row.file.and_then(|id| self.files.iter().find(|f| f.id == id));
            if file.is_some_and(|f| f.dataset.is_none()) {
                // Nobody knows yet how much there is in it.
                continue;
            }
            let id = channels::list::group_id(&node.row);
            if !self.seen.contains(&id) {
                let n = count_leaves(node);
                let total = file.and_then(|f| f.dataset.as_ref()).map_or(0, |d| d.series.len());
                let few = match self.searching {
                    true => self.matches > 0 && self.matches < AUTO_OPEN_BELOW,
                    false => total <= AUTO_OPEN_BELOW && n <= AUTO_OPEN_BELOW,
                };
                if above && few {
                    self.open.insert(id.clone());
                }
                if n > 0 {
                    self.seen.insert(id.clone());
                }
            }
            let open = self.open.contains(&id);
            self.groups(&node.children, open);
        }
    }
}

/// A group of the channel browser that is no file.
fn dim_row(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    (response, twice): (&egui::Response, bool),
    dimension: Dimension,
    name: &str,
    depth: usize,
    _shown: usize,
    open: bool,
    file: Option<FileId>,
    id: &str,
) {
    let t = carbon::of(ui);
    app.tree.drawn.dims.push((id.to_owned(), rect));
    let selected = app.tree.marked_group.as_deref() == Some(id);
    row_background(ui, rect, selected, response.hovered());
    let badge = icon_rect(rect, depth);
    let arrow_rect = arrow_rect(badge, rect);
    if app.tree.view.layout == Layout::Tree
        && arrow(ui, arrow_rect, open, ui.scope_id().with(("dim arrow", id)))
    {
        toggle_dim_group(app, id, open);
        return;
    }
    let mut right = rect.right();
    if dimension == Dimension::File {
        if let Some(file_id) = file {
            let h = rect.height();
            let close_rect = Rect::from_min_max(
                egui::pos2(right - h, rect.top()),
                egui::pos2(right, rect.bottom()),
            );
            if rect.width() > h * 3.0 {
                let close = chrome::close_button(
                    ui,
                    close_rect,
                    ui.scope_id().with(("close nested", file_id, depth, name)),
                    tr!("tree-close"),
                );
                if close.clicked() {
                    app.act(Action::CloseFile(file_id));
                    return;
                }
                right -= h + 4.0;
            }
        }
    }
    let x = after(badge);
    let font = carbon::semibold(carbon::BODY);
    let room = (right - x - 8.0).max(10.0);
    let colour = group_rgb(app, dimension, name);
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
    if twice && app.tree.view.layout == Layout::Tree {
        toggle_dim_group(app, id, open);
    } else if response.clicked() {
        app.tree.marked_group = Some(id.to_owned());
        if let Some(file) = file {
            app.act(Action::Select(Selection::File(file)));
        }
    }
    dim_menu(ui, app, response, id, file);
}

fn toggle_dim_group(app: &mut App, id: &str, open: bool) {
    if open {
        app.tree.open_groups.remove(id);
    } else {
        app.tree.open_groups.insert(id.to_owned());
    }
}

fn dim_menu(
    _ui: &mut Ui,
    app: &mut App,
    response: &egui::Response,
    id: &str,
    file: Option<FileId>,
) {
    let menu = carbon::context_menu(response);
    menu.id(egui::Id::unique(("dim menu", id))).show(|ui| {
        expand_items(
            ui,
            app,
            |app| open_this_group(app, id),
            |app| close_this_group(app, id),
            |app| {
                expand_browser_node(app, id, file);
            },
        );
        if !app.tree.view.filter.is_empty() {
            let item = carbon::menu_item(ui, tr!("tree-filter-clear-all"));
            app.tree.drawn.menu.push((tr!("tree-filter-clear-all").to_owned(), item.rect));
            if item.clicked() {
                app.tree.view.filter.clear();
                ui.close();
            }
        }
        let item = carbon::menu_item(ui, tr!("tree-select-visible"));
        app.tree.drawn.menu.push((tr!("tree-select-visible").to_owned(), item.rect));
        if item.hint(tr!("tree-select-visible.hint")).clicked() {
            let keys = channels_under(app, id);
            take_chosen(app, keys, ui.input(|i| i.modifiers.ctrl || i.modifiers.command));
            ui.close();
        }
        plot_items(ui, app, Some(channels_under(app, id)));
        if let Some(file) = file {
            alias_items(ui, app, Named::File(file));
        }
    });
}

fn expand_browser_node(app: &mut App, id: &str, file: Option<FileId>) {
    open_under(&app.tree.browser_nodes, id, &mut app.tree.open_groups);
    if let Some(file) = file {
        app.tree.expanded.insert(Node::File(file), true);
        expand_mdf_file(app, file);
    }
    app.tree.expanded_version += 1;
}

fn expand_items(
    ui: &mut Ui,
    app: &mut App,
    expand: impl FnOnce(&mut App),
    collapse: impl FnOnce(&mut App),
    expand_all: impl FnOnce(&mut App),
) {
    // A list has everything open: there they are shown, and do nothing.
    let folds = app.tree.view.layout == Layout::Tree;
    let item = |ui: &mut Ui, app: &mut App, text: &str| {
        let item = ui.add_enabled_ui(folds, |ui| carbon::menu_item(ui, text)).inner;
        app.tree.drawn.menu.push((text.to_owned(), item.rect));
        let clicked = folds && item.clicked();
        if clicked {
            ui.close();
        }
        clicked
    };
    if item(ui, app, tr!("tree-expand")) {
        expand(app);
    }
    if item(ui, app, tr!("tree-collapse")) {
        collapse(app);
    }
    if item(ui, app, tr!("tree-expand-all")) {
        expand_all(app);
    }
}

fn open_this_group(app: &mut App, id: &str) {
    app.tree.open_groups.insert(id.to_owned());
}

fn close_this_group(app: &mut App, id: &str) {
    app.tree.open_groups.remove(id);
}

fn open_file_root(app: &mut App, file: FileId) {
    app.tree.open_groups.insert(channels::list::file_root_id(file));
    app.tree.expanded.insert(Node::File(file), true);
    app.tree.expanded_version += 1;
}

fn close_file_root(app: &mut App, file: FileId) {
    app.tree.open_groups.remove(&channels::list::file_root_id(file));
    app.tree.expanded.insert(Node::File(file), false);
    app.tree.expanded_version += 1;
}

fn open_mdf_group(app: &mut App, file: FileId, group: GroupId) {
    app.tree.expanded.insert(Node::Group(file, group), true);
    app.tree.expanded_version += 1;
}

fn close_mdf_group(app: &mut App, file: FileId, group: GroupId) {
    app.tree.expanded.insert(Node::Group(file, group), false);
    app.tree.expanded_version += 1;
}

/// Close every group, so that only the first level of the tree remains.
pub(super) fn collapse_all(app: &mut App) {
    app.tree.open_groups.clear();
    let files: Vec<(FileId, Vec<GroupId>)> = app
        .files
        .iter()
        .map(|file| {
            let groups = file
                .dataset
                .as_ref()
                .map(|ds| ds.groups.iter().map(|g| g.id).collect())
                .unwrap_or_default();
            (file.id, groups)
        })
        .collect();
    for (file, groups) in files {
        app.tree.expanded.insert(Node::File(file), false);
        for group in groups {
            app.tree.expanded.insert(Node::Group(file, group), false);
        }
    }
    app.tree.expanded_version += 1;
}

/// The group known by `id`, if the tree has it.
fn node_under<'a>(
    nodes: &'a [channels::list::ChannelNode],
    id: &str,
) -> Option<&'a channels::list::ChannelNode> {
    for node in nodes {
        if !node.row.is_group {
            continue;
        }
        if channels::list::group_id(&node.row) == id {
            return Some(node);
        }
        if let Some(found) = node_under(&node.children, id) {
            return Some(found);
        }
    }
    None
}

/// Whether a series is one to look at: it can be plotted, and is not the time of others.
fn is_channel(app: &App, key: SeriesKey) -> bool {
    app.info(key).is_some_and(|s| s.dtype.is_plottable() && !s.is_master)
}

/// What Select All and Plot take of the group `id`.
fn channels_under(app: &App, id: &str) -> Vec<SeriesKey> {
    let keys = keys_under(&app.tree.browser_nodes, id);
    keys.into_iter().filter(|key| is_channel(app, *key)).collect()
}

/// The leaves under the group `id`, in the order of the tree.
fn keys_under(nodes: &[channels::list::ChannelNode], id: &str) -> Vec<SeriesKey> {
    node_under(nodes, id)
        .map(|node| channels::list::visible_keys(std::slice::from_ref(node)))
        .unwrap_or_default()
}

/// The leaves under the file root of `file`, if that file is a root of the tree.
fn keys_of_file_root(
    nodes: &[channels::list::ChannelNode],
    file: FileId,
) -> Option<Vec<SeriesKey>> {
    nodes
        .iter()
        .find(|node| node.row.is_group && node.row.file == Some(file))
        .map(|node| channels::list::visible_keys(std::slice::from_ref(node)))
}

fn open_under(nodes: &[channels::list::ChannelNode], id: &str, open: &mut HashSet<String>) -> bool {
    for node in nodes {
        if !node.row.is_group {
            continue;
        }
        if channels::list::group_id(&node.row) == id {
            collect_group_ids(std::slice::from_ref(node), open);
            return true;
        }
        if open_under(&node.children, id, open) {
            return true;
        }
    }
    false
}

fn expand_mdf_file(app: &mut App, file: FileId) {
    let Some(ds) = app.dataset(file).cloned() else { return };
    for group in &ds.groups {
        app.tree.expanded.insert(Node::Group(file, group.id), true);
    }
}

fn expand_mdf_group(app: &mut App, file: FileId, group: GroupId) {
    app.tree.expanded.insert(Node::Group(file, group), true);
    let Some(ds) = app.dataset(file).cloned() else { return };
    for child in &ds.groups {
        let mut walk = child.parent;
        while let Some(parent) = walk {
            if parent == group {
                app.tree.expanded.insert(Node::Group(file, child.id), true);
                break;
            }
            walk = ds.group(parent).and_then(|g| g.parent);
        }
    }
    app.tree.expanded_version += 1;
}

/// Draw one of the rows. It may have been clicked `twice` though it was not under the pointer any
/// more: see [`Adds::twice`].
fn draw_row(ui: &mut Ui, app: &mut App, row: &Row, rect: Rect, twice: bool) {
    let id = match row {
        Row::Dim { id, .. } => egui::Id::unique(("tree dim", id.as_str())),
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
        Row::Series { key, depth, hits, by_file, as_file } => {
            series_row(ui, app, rect, (&response, twice), *key, *depth, hits, *by_file, *as_file)
        }

        Row::Dim { dimension, name, depth, shown, open, file, id } => dim_row(
            ui,
            app,
            rect,
            (&response, twice),
            *dimension,
            name,
            *depth,
            *shown,
            *open,
            *file,
            id,
        ),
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
    let badge_rect = icon_rect(rect, 0);
    app.tree.drawn.files.push((id, badge_rect));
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
    // Only a tree opens and closes: in a list everything is open, and there is no caret.
    let folds = !compact && has_children && app.tree.view.layout == Layout::Tree;
    if folds && arrow(ui, arrow_rect, open, ui.scope_id().with(("file arrow", id))) {
        toggle_file_group(app, id, open);
        return;
    }
    if folds && twice {
        toggle_file_group(app, id, open);
    } else if response.clicked() {
        app.tree.marked_group = None;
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
    let lit = response.hovered() || app.tree.lit == Some(MadeOf::Group(file, group));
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
    let folds = app.tree.view.layout == Layout::Tree;
    if folds && arrow(ui, arrow_rect, open, ui.scope_id().with(("group arrow", file, group.0))) {
        app.tree.toggle(Node::Group(file, group), open);
        return;
    }
    if folds && twice {
        app.tree.toggle(Node::Group(file, group), open);
    } else if response.clicked() {
        app.tree.marked_group = None;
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
    as_file: bool,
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

    // A mark where the series is plotted; there is no checkbox.
    let box_rect = icon_rect(rect, depth);
    if !kpis && plotted {
        ui.painter().circle_filled(box_rect.center(), 3.5, t.interactive);
    } else if !kpis {
        ui.painter().circle_stroke(box_rect.center(), 3.5, Stroke::new(1.0, t.border_subtle_01));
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
    let file_name = overview_file_name(app, app.root(key.file));
    let (name, ink) = match &made {
        Some((label, ..)) => (label.as_str(), kind.colour(t)),
        None if as_file => (file_name.text(), t.text_primary),
        None => (s.name.as_str(), t.text_primary),
    };
    let (font, ink) = name_look(t, has_kpis, ink);
    // There it is called after that as well, and what made it is in its colour.
    let elsewhere =
        made.is_some() && !by_file && !as_file && app.tree.elsewhere.contains(&key.file);
    let mut name = match elsewhere {
        true => app.series_name(key).without_ai(),
        false if as_file => file_name.clone(),
        false => Name::after(app.aliases.of(Named::Series(key)), name),
    };
    if by_file && !as_file {
        name = name.with(" · ").and(&file_name);
    }
    let text_colour = match colour {
        Some(rgb) => rgb_colour(channels::ink_on(rgb)),
        None if numbers => ink,
        None => t.text_disabled,
    };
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
        _ => app.unit_of(key).label().to_owned(),
    };
    let (unit, unit_w) = match unit.as_str() {
        "" => (unit, 0.0),
        _ => {
            let font = carbon::sans(carbon::LABEL);
            let unit = fitted(ui, &unit, &font, (room - UNIT_GAP) / 2.0);
            let unit_ink =
                colour.map(|rgb| rgb_colour(channels::ink_on(rgb))).unwrap_or(t.text_secondary);
            let galley = ui.painter().layout_no_wrap(unit.clone(), font, unit_ink);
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
        let unit_ink =
            colour.map(|rgb| rgb_colour(channels::ink_on(rgb))).unwrap_or(t.text_secondary);
        let format = TextFormat::simple(carbon::sans(carbon::LABEL), unit_ink);
        job.append(&unit, UNIT_GAP, format);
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
        if matches!(source, MadeOf::File(_) | MadeOf::Group(..)) {
            expand_items(
                ui,
                app,
                |app| match source {
                    MadeOf::File(file) => open_file_root(app, file),
                    MadeOf::Group(file, group) => open_mdf_group(app, file, group),
                    MadeOf::Series(_) => {}
                },
                |app| match source {
                    MadeOf::File(file) => close_file_root(app, file),
                    MadeOf::Group(file, group) => close_mdf_group(app, file, group),
                    MadeOf::Series(_) => {}
                },
                |app| match source {
                    MadeOf::File(file) => {
                        expand_browser_node(app, &channels::list::file_root_id(file), Some(file));
                    }
                    MadeOf::Group(file, group) => expand_mdf_group(app, file, group),
                    MadeOf::Series(_) => {}
                },
            );
        }
        browser_items(ui, app, source, true);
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
fn browser_items(ui: &mut Ui, app: &mut App, source: MadeOf, select: bool) {
    if let MadeOf::Series(key) = source {
        if !app.tree.chosen.contains(&key) {
            app.tree.chosen.clear();
            app.tree.chosen.insert(key);
        }
        let info = app.info(key);
        let file_name = app.file(key.file).map(OpenFile::name).unwrap_or_default();
        let unit = info
            .map(|_| ChannelRecord::unit_label(unit_text(&app.unit_of(key)), tr!("tree-no-unit")));
        let name = info.map(|s| s.name.clone()).unwrap_or_default();
        let filters = [
            (Dimension::File, file_name),
            (Dimension::Channel, name),
            (Dimension::Unit, unit.unwrap_or_default()),
        ];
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
    if !app.tree.view.filter.is_empty() {
        let item = carbon::menu_item(ui, tr!("tree-filter-clear-all"));
        app.tree.drawn.menu.push((tr!("tree-filter-clear-all").to_owned(), item.rect));
        if item.clicked() {
            app.tree.view.filter.clear();
            ui.close();
        }
    }
    if select {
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
    }
    if matches!(source, MadeOf::Series(_)) {
        let hide = carbon::menu_item(ui, tr!("tree-hide-selected"));
        app.tree.drawn.menu.push((tr!("tree-hide-selected").to_owned(), hide.rect));
        if hide.clicked() {
            let ids: Vec<_> = chosen_or_focus(app);
            app.tree.view.filter.hide_channels(&ids);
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
    let under = match source {
        MadeOf::Series(_) => None,
        MadeOf::File(_) | MadeOf::Group(..) => Some(keys_of_made(app, source)),
    };
    plot_items(ui, app, under);
}

/// The plot submenu. `under` is the channels of a node; none plots the selection.
fn plot_items(ui: &mut Ui, app: &mut App, under: Option<Vec<SeriesKey>>) {
    if app.on_kpis() {
        return;
    }
    carbon::menu_divider(ui);
    let title = tr!("tree-plot-menu");
    let item = carbon::submenu(ui, title, None, |ui| {
        for (label, mode) in [
            (tr!("tree-plot-own"), None),
            (tr!("tree-plot-one"), Some(crate::layout::GroupMode::Same)),
        ] {
            let entry = carbon::menu_item(ui, label);
            app.tree.drawn.menu.push((label.to_owned(), entry.rect));
            if entry.clicked() {
                match &under {
                    Some(keys) => plot_these(app, keys.clone(), mode),
                    None => plot_chosen(app, mode),
                }
                ui.close();
            }
        }
        let entry = carbon::menu_item(ui, tr!("tree-plot-unit"));
        app.tree.drawn.menu.push((tr!("tree-plot-unit").to_owned(), entry.rect));
        if entry.clicked() {
            match &under {
                Some(keys) => plot_these_by(app, keys.clone(), Dimension::Unit),
                None => plot_chosen_by(app, Dimension::Unit),
            }
            ui.close();
        }
        let entry = carbon::menu_item(ui, tr!("tree-plot-name"));
        app.tree.drawn.menu.push((tr!("tree-plot-name").to_owned(), entry.rect));
        if entry.clicked() {
            match &under {
                Some(keys) => plot_these_by(app, keys.clone(), Dimension::Channel),
                None => plot_chosen_by(app, Dimension::Channel),
            }
            ui.close();
        }
        let entry = carbon::menu_item(ui, tr!("tree-same-name"));
        app.tree.drawn.menu.push((tr!("tree-same-name").to_owned(), entry.rect));
        if entry.clicked() {
            match &under {
                Some(keys) => plot_same_name_of(app, keys.clone()),
                None => plot_same_name(app),
            }
            ui.close();
        }
    });
    app.tree.drawn.menu.push((title.to_owned(), item.rect));
    carbon::menu_divider(ui);
}

/// The channels a file root or an MDF group holds, as Select All takes them.
fn keys_of_made(app: &App, source: MadeOf) -> Vec<SeriesKey> {
    match source {
        MadeOf::File(file) => match keys_of_file_root(&app.tree.browser_nodes, file) {
            Some(keys) => keys.into_iter().filter(|key| is_channel(app, *key)).collect(),
            None => app.tree.selectable.iter().copied().filter(|k| k.file == file).collect(),
        },
        MadeOf::Group(file, group) => app
            .tree
            .selectable
            .iter()
            .copied()
            .filter(|k| k.file == file && app.is_from(*k, MadeOf::Group(file, group)))
            .collect(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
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
            .find(|(name, _)| name == "each on its own")
            .map(|(_, rect)| rect.center())
            .unwrap_or_else(|| panic!("each on its own: {:?}", app.tree.drawn.menu));
        click_at(ctx, app, inner);
    }

    fn open_every_group(app: &mut App) {
        collect_group_ids(&app.tree.browser_nodes, &mut app.tree.open_groups);
        for file in &app.files {
            app.tree.expanded.insert(Node::File(file.id), true);
        }
    }

    fn opened() -> (App, egui::Context) {
        let mut app = App::new();
        app.tree.view.layout = Layout::List;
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
        take_chosen(&mut app, keys, false);
        plot_chosen_by(&mut app, Dimension::Unit);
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
        assert_eq!(Dress::of(&app, b).lit, true);
        assert_eq!(Dress::of(&app, a).lit, false);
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
        app.tree.view.layout = Layout::Tree;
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
            if ready && !app.tree.browser_nodes.is_empty() {
                return (app, ctx);
            }
            assert!(start.elapsed() < Duration::from_secs(15), "the channel tree did not appear");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn select_all_on_a_file_root_takes_only_that_file() {
        let (mut app, _) = opened_files(&["hdf5/runs.h5", "hdf5/runs_latest.h5"]);
        let roots: Vec<_> =
            app.tree.browser_nodes.iter().filter_map(|node| node.row.file).collect();
        assert!(roots.len() >= 2, "two file roots: {roots:?}");
        let first = roots[0];
        let keys = keys_of_file_root(&app.tree.browser_nodes, first).expect("file root");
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
        app.tree.view.group_by = vec![Dimension::Unit, Dimension::File];
        frame(&ctx, &mut app);
        let mut nested = None;
        for unit in &app.tree.browser_nodes {
            for file in &unit.children {
                if file.row.dimension == Some(Dimension::File) {
                    nested = Some((unit, file));
                    break;
                }
            }
            if nested.is_some() {
                break;
            }
        }
        let (unit, file) = nested.expect("a file under a unit");
        let id = channels::list::group_id(&file.row);
        let keys = keys_under(&app.tree.browser_nodes, &id);
        assert!(!keys.is_empty());
        let under_unit = channels::list::visible_keys(std::slice::from_ref(unit));
        assert!(keys.iter().all(|key| under_unit.contains(key)));
        if let Some(file_id) = file.row.file {
            let elsewhere: Vec<_> = app
                .tree
                .browser_nodes
                .iter()
                .filter(|node| {
                    channels::list::group_id(&node.row) != channels::list::group_id(&unit.row)
                })
                .flat_map(|node| channels::list::visible_keys(std::slice::from_ref(node)))
                .filter(|key| key.file == file_id)
                .collect();
            assert!(
                elsewhere.iter().all(|key| !keys.contains(key)),
                "the nested file took leaves from another unit: {elsewhere:?}"
            );
        }
        take_chosen(&mut app, keys.clone(), false);
        assert_eq!(app.tree.chosen.len(), keys.len());
    }

    #[test]
    fn a_click_on_a_nested_file_marks_only_that_node() {
        let (mut app, ctx) = opened_files(&["hdf5/runs.h5", "hdf5/runs_latest.h5"]);
        app.tree.view.group_by = vec![Dimension::Unit, Dimension::File];
        frame(&ctx, &mut app);
        open_every_group(&mut app);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let mut same_file = Vec::new();
        for unit in &app.tree.browser_nodes {
            for file in &unit.children {
                if file.row.dimension == Some(Dimension::File) {
                    same_file.push((channels::list::group_id(&file.row), file.row.file));
                }
            }
        }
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
            .map(|(id, _)| id.clone())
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
        assert_eq!(app.tree.marked_group.as_deref(), Some(first_id.as_str()));
        assert_ne!(app.tree.marked_group.as_deref(), Some(other_id.as_str()));
        if let Some(file) = file_id {
            assert_eq!(app.selection, Selection::File(file));
        }
    }

    #[test]
    fn a_click_on_a_unit_marks_only_that_node() {
        let (mut app, ctx) = opened_files(&["hdf5/runs.h5", "hdf5/runs_latest.h5"]);
        app.tree.view.group_by = vec![Dimension::File, Dimension::Unit];
        frame(&ctx, &mut app);
        open_every_group(&mut app);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let mut units = Vec::new();
        for file in &app.tree.browser_nodes {
            for unit in &file.children {
                if unit.row.dimension == Some(Dimension::Unit) {
                    units.push((channels::list::group_id(&unit.row), unit.row.raw_name.clone()));
                }
            }
        }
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
            .map(|(id, _)| id.clone())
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
        assert_eq!(app.tree.marked_group.as_deref(), Some(first_id.as_str()));
        assert_ne!(app.tree.marked_group.as_deref(), Some(other_id.as_str()));
    }

    #[test]
    fn plot_from_a_file_node_draws_its_channels_without_select_all() {
        let (mut app, ctx) = opened_files(&["hdf5/runs.h5"]);
        frame(&ctx, &mut app);
        let file = app.files[0].id;
        let keys = keys_of_file_root(&app.tree.browser_nodes, file).expect("file root");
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
        app.tree.view.group_by = vec![Dimension::Unit];
        frame(&ctx, &mut app);
        open_every_group(&mut app);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let unit = app
            .tree
            .browser_nodes
            .iter()
            .find(|node| node.row.dimension == Some(Dimension::Unit))
            .expect("a unit");
        let id = channels::list::group_id(&unit.row);
        let keys = keys_under(&app.tree.browser_nodes, &id);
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
