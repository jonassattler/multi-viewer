//! The left panel: every opened file and its series, a search over them, and the boxes
//! that put a series into the plot. A file with CAN frames has a DBC tag beside its name,
//! green once a DBC decodes them. Drawn as Carbon's tree view, extra small.
//!
//! The tree is flattened into rows, rebuilt only when what they depend on changes, and drawn
//! with `show_rows`, so a file of tens of thousands of channels scrolls as fast as one of
//! ten.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::ops::Range;

use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use tsmodel::{Dataset, GroupId, GroupKind, SeriesId, SeriesInfo, Unit};

use crate::app::{Action, App, Selection};
use crate::carbon::{self, Button, Icon, Size};
use crate::chrome;
use crate::files::{FileId, OpenFile, SeriesKey, Status};
use crate::layout::Dragged;
use crate::search::Pattern;
use crate::text;
use crate::units::{self, QuantityFilter};

/// The series of one container that matched, with what of their names to highlight.
type Hits = Vec<(SeriesId, Vec<Range<usize>>)>;

/// Up to this many matches, a search opens every file to show them (UI.md).
pub const AUTO_OPEN_BELOW: usize = 100;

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
    pub case_sensitive: bool,
    /// Match the comment and the unit as well as the name.
    pub search_comments: bool,
    pub only_plotted: bool,
    pub only_unclear: bool,
    pub hide_unplottable: bool,
    pub hide_empty: bool,
    /// Every series straight under its file, without groups.
    pub flat: bool,
    pub sort_by_name: bool,
}

impl Filters {
    fn narrows(&self) -> bool {
        self.unit.is_some()
            || self.quantity.is_some()
            || self.file.is_some()
            || self.only_plotted
            || self.only_unclear
            || self.hide_unplottable
            || self.hide_empty
    }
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
    Series {
        key: SeriesKey,
        depth: usize,
        hits: Vec<Range<usize>>,
    },
    /// Under an open file that shows no series: why not.
    Empty {
        file: FileId,
        searching: bool,
    },
}

#[derive(Default)]
pub struct TreeState {
    pub search: String,
    pub filters: Filters,
    /// What the user opened or closed by hand; forgotten when the search changes, so the
    /// automatic rule applies again.
    expanded: HashMap<Node, bool>,
    expanded_version: u64,
    built_for: Option<u64>,
    last_query: Option<(String, Filters)>,
    pub rows: Vec<Row>,
    /// Series matching the search and filters.
    pub matches: usize,
    /// Those of them Select All plots: every one that can be plotted and is not a time.
    pub selectable: Vec<SeriesKey>,
    /// Series Select All waits to plot until the user says yes.
    pub confirm: Option<Vec<SeriesKey>>,
    pub units: Vec<(String, usize)>,
}

/// What a unit is filtered by: its UCUM code, so `km/h` and `kph` are one entry.
pub fn unit_key(unit: &Unit) -> String {
    unit.ucum.clone().or_else(|| unit.raw.clone()).unwrap_or_default()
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
    /// set by hand, which the quantity and unit filters read instead of the file's.
    pub fn refresh(
        &mut self,
        app_files: &[OpenFile],
        plotted: &[SeriesKey],
        generation: u64,
        assigned: &HashMap<SeriesKey, Unit>,
    ) {
        let query = (self.search.clone(), self.filters.clone());
        if self.last_query.as_ref() != Some(&query) {
            self.expanded.clear();
            self.last_query = Some(query);
        }
        let mut h = DefaultHasher::new();
        generation.hash(&mut h);
        self.search.hash(&mut h);
        self.filters.hash(&mut h);
        self.expanded_version.hash(&mut h);
        if self.filters.only_plotted {
            plotted.hash(&mut h);
        }
        if self.filters.quantity.is_some() || self.filters.unit.is_some() {
            // Assigned units can change what the two filters pick out; sorted, so that
            // only the contents of the map decide.
            let mut assigned: Vec<(&SeriesKey, String)> =
                assigned.iter().map(|(k, u)| (k, unit_key(u))).collect();
            assigned.sort_by_key(|(k, _)| (k.file, k.series));
            assigned.hash(&mut h);
        }
        let key = h.finish();
        if self.built_for == Some(key) {
            return;
        }
        self.built_for = Some(key);
        self.build(app_files, plotted, assigned);
    }

    fn build(
        &mut self,
        files: &[OpenFile],
        plotted: &[SeriesKey],
        assigned: &HashMap<SeriesKey, Unit>,
    ) {
        let pattern = Pattern::new(&self.search, self.filters.case_sensitive);
        let searching = !pattern.is_empty() || self.filters.narrows();
        let f = &self.filters;

        // Units over every file, for the filter's list; assigned units count as the file's.
        let mut units: BTreeMap<String, usize> = BTreeMap::new();
        for file in files {
            let Some(ds) = &file.dataset else { continue };
            for s in &ds.series {
                let key = SeriesKey { file: file.id, series: s.id };
                let unit = assigned.get(&key).unwrap_or(&s.unit);
                *units.entry(unit_key(unit)).or_default() += 1;
            }
        }
        self.units = units.into_iter().collect();

        // What matches, file by file.
        let mut found: Vec<(FileId, Hits)> = Vec::new();
        for file in files {
            if f.file.is_some_and(|id| id != file.id) {
                continue;
            }
            let mut hits = Vec::new();
            if let Some(ds) = &file.dataset {
                for s in &ds.series {
                    let key = SeriesKey { file: file.id, series: s.id };
                    if let Some(h) =
                        matches(&pattern, f, ds, s, file.id, assigned.get(&key), plotted)
                    {
                        hits.push((s.id, h));
                    }
                }
            }
            found.push((file.id, hits));
        }
        self.matches = found.iter().map(|(_, h)| h.len()).sum();
        self.selectable = found
            .iter()
            .filter_map(|(id, hits)| {
                let ds = files.iter().find(|x| x.id == *id)?.dataset.as_ref()?;
                Some(hits.iter().filter_map(move |(sid, _)| {
                    let s = ds.series(*sid)?;
                    (s.dtype.is_plottable() && !s.is_master)
                        .then_some(SeriesKey { file: *id, series: *sid })
                }))
            })
            .flatten()
            .collect();
        let auto_open = self.matches < AUTO_OPEN_BELOW;

        let mut rows = Vec::new();
        let single = files.len() == 1;
        for (id, hits) in found {
            let file = files.iter().find(|x| x.id == id).expect("listed above");
            let total = file.dataset.as_ref().map_or(0, |d| d.series.len());
            // A file stays listed when nothing in it matches; it opens by itself only when
            // there is something in it to show.
            let default = if searching {
                auto_open && !hits.is_empty()
            } else {
                single || total <= AUTO_OPEN_BELOW
            };
            let open = self.expanded.get(&Node::File(id)).copied().unwrap_or(default);
            rows.push(Row::File { file: id, shown: hits.len(), total, open });
            let Some(ds) = &file.dataset else { continue };
            if !open {
                continue;
            }
            if hits.is_empty() {
                rows.push(Row::Empty { file: id, searching: total > 0 });
                continue;
            }
            let mut hits = hits;
            if f.sort_by_name {
                hits.sort_by_cached_key(|(sid, _)| {
                    ds.series(*sid).map(|s| s.name.to_lowercase()).unwrap_or_default()
                });
            }
            if f.flat || ds.groups.is_empty() {
                rows.extend(hits.into_iter().map(|(series, hits)| Row::Series {
                    key: SeriesKey { file: id, series },
                    depth: 1,
                    hits,
                }));
                continue;
            }
            self.group_rows(&mut rows, ds, id, hits, searching, auto_open);
        }
        self.rows = rows;
    }

    fn group_rows(
        &self,
        rows: &mut Vec<Row>,
        ds: &Dataset,
        file: FileId,
        hits: Hits,
        searching: bool,
        auto_open: bool,
    ) {
        let mut by_group: HashMap<Option<GroupId>, Hits> = HashMap::new();
        for (sid, h) in hits {
            let g = ds.series(sid).and_then(|s| s.group);
            by_group.entry(g).or_default().push((sid, h));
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
        let many_groups = ds.groups.len() > 8;

        #[allow(clippy::too_many_arguments)]
        fn emit(
            state: &TreeState,
            rows: &mut Vec<Row>,
            file: FileId,
            g: GroupId,
            depth: usize,
            children: &HashMap<Option<GroupId>, Vec<GroupId>>,
            by_group: &mut HashMap<Option<GroupId>, Hits>,
            memo: &mut HashMap<GroupId, usize>,
            open_default: &dyn Fn(usize) -> bool,
        ) {
            let shown = count(g, children, by_group, memo);
            if shown == 0 {
                return;
            }
            let open = state
                .expanded
                .get(&Node::Group(file, g))
                .copied()
                .unwrap_or_else(|| open_default(shown));
            rows.push(Row::Group { file, group: g, depth, shown, open });
            if !open {
                return;
            }
            if let Some(series) = by_group.remove(&Some(g)) {
                rows.extend(series.into_iter().map(|(series, hits)| Row::Series {
                    key: SeriesKey { file, series },
                    depth: depth + 1,
                    hits,
                }));
            }
            for &c in children.get(&Some(g)).map(Vec::as_slice).unwrap_or_default() {
                emit(state, rows, file, c, depth + 1, children, by_group, memo, open_default);
            }
        }

        let open_default = |shown: usize| {
            if searching {
                auto_open
            } else {
                !many_groups && shown <= AUTO_OPEN_BELOW
            }
        };
        // Series outside any group first, then the groups at the top.
        if let Some(series) = by_group.remove(&None) {
            rows.extend(series.into_iter().map(|(series, hits)| Row::Series {
                key: SeriesKey { file, series },
                depth: 1,
                hits,
            }));
        }
        for &g in children.get(&None).map(Vec::as_slice).unwrap_or_default() {
            emit(self, rows, file, g, 1, &children, &mut by_group, &mut memo, &open_default);
        }
    }
}

/// Whether a series passes the search and the filters, and what of its name to highlight.
/// `assigned`, if given, is the unit set by hand and replaces the file's.
fn matches(
    pattern: &Pattern,
    f: &Filters,
    ds: &Dataset,
    s: &SeriesInfo,
    file: FileId,
    assigned: Option<&Unit>,
    plotted: &[SeriesKey],
) -> Option<Vec<Range<usize>>> {
    let unit = assigned.unwrap_or(&s.unit);
    if f.unit.as_ref().is_some_and(|u| *u != unit_key(unit)) {
        return None;
    }
    if let Some(q) = &f.quantity {
        let holds = match q {
            QuantityFilter::Unknown => units::classify(unit).is_none(),
            QuantityFilter::Measure(m) => units::classify(unit) == Some(*m),
        };
        if !holds {
            return None;
        }
    }
    if f.hide_unplottable && !s.dtype.is_plottable() {
        return None;
    }
    if f.hide_empty && s.len == 0 {
        return None;
    }
    if f.only_unclear && !ds.time_base(s.time_base).is_some_and(|t| t.confidence.needs_attention())
    {
        return None;
    }
    if f.only_plotted && !plotted.contains(&SeriesKey { file, series: s.id }) {
        return None;
    }
    if let Some(h) = pattern.find(&s.name) {
        return Some(h);
    }
    if f.search_comments {
        let extra = [s.comment.as_deref(), s.unit.raw.as_deref(), s.unit.ucum.as_deref()];
        if extra.into_iter().flatten().any(|t| pattern.matches(t)) {
            return Some(Vec::new());
        }
    }
    None
}

// --- drawing --------------------------------------------------------------------------------

/// A row's height: Carbon's extra small tree node.
const ROW_H: f32 = 24.0;
/// What each level of the tree is indented by.
const INDENT: f32 = 16.0;

pub fn show(ui: &mut Ui, app: &mut App) {
    search_field(ui, app);
    ui.add_space(4.0);
    carbon::accordion("Additional options").id_salt("tree options").show(ui, |ui| options(ui, app));
    ui.add_space(4.0);

    let plotted: Vec<SeriesKey> = app.pane.model.plotted().collect();
    app.tree.refresh(&app.files, &plotted, app.generation, &app.unit_overrides);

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
                let text = format!("{} of {} series", app.tree.matches, total);
                ui.label(carbon::numbers_in(&text, carbon::LABEL, t.text_secondary));
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                let half = ((ui.available_width() - 1.0) / 2.0).floor();
                let any = !plotted.is_empty();
                if ui
                    .add_enabled(any, Button::secondary("Remove All").width(half))
                    .on_hover_text("Untick every time series: the plot pane is emptied")
                    .clicked()
                {
                    app.act(Action::RemoveAll);
                }
                select_all_button(ui, app, &plotted, half);
            });
        });
    confirm_select_all(ui, app);

    if app.files.is_empty() {
        empty(ui, app);
        return;
    }

    let rows = std::mem::take(&mut app.tree.rows);
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("tree rows").show_rows(
        ui,
        ROW_H,
        rows.len(),
        |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for row in &rows[range] {
                draw_row(ui, app, row, ROW_H);
            }
        },
    );
    app.tree.rows = rows;
}

/// No files yet: Carbon's empty state, with the one thing to do.
fn empty(ui: &mut Ui, app: &mut App) {
    let t = carbon::of(ui);
    ui.add_space(32.0);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(RichText::new("No files open").font(carbon::semibold(carbon::BODY)));
        ui.label(
            RichText::new("Open MDF, RPC III or Parquet files, or drop them onto the window.")
                .color(t.text_secondary),
        );
        ui.add_space(8.0);
        if ui.add(Button::primary("Open files").icon(Icon::FolderOpen)).clicked() {
            app.act(Action::OpenDialog);
        }
    });
}

/// What Select All would plot now: what the search and options show, less what is plotted.
pub fn select_all(app: &App) -> Vec<SeriesKey> {
    let plotted: std::collections::HashSet<SeriesKey> = app.pane.model.plotted().collect();
    app.tree.selectable.iter().copied().filter(|k| !plotted.contains(k)).collect()
}

/// Select All: tick every series listed -- with a search, every one found.
fn select_all_button(ui: &mut Ui, app: &mut App, plotted: &[SeriesKey], width: f32) {
    let any = app.tree.selectable.iter().any(|k| !plotted.contains(k));
    let what = if app.tree.searching() { "series found" } else { "series" };
    let response = ui
        .add_enabled(any, Button::primary("Select All").width(width))
        .on_hover_text(format!(
            "Tick every one of the {what} that can be plotted: each gets a plot of its own"
        ))
        .on_disabled_hover_text(format!("Every one of the {what} that can be plotted is ticked"));
    if response.clicked() {
        let keys = select_all(app);
        if keys.len() > SELECT_ALL_ASK {
            app.tree.confirm = Some(keys);
        } else {
            app.act(Action::PlotAll(keys));
        }
    }
}

/// Before Select All plots many series: whether it should. Carbon's modal: its title and
/// text, the buttons across its foot.
fn confirm_select_all(ui: &mut Ui, app: &mut App) {
    let Some(n) = app.tree.confirm.as_ref().map(Vec::len) else { return };
    let t = carbon::of(ui);
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("select all"))
        .frame(egui::Frame::new().fill(t.layer_01).shadow(ui.visuals().window_shadow))
        .backdrop_color(t.overlay)
        .show(ui.ctx(), |ui| {
            let width = 400.0;
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            egui::Frame::new()
                .inner_margin(egui::Margin { left: 16, right: 16, top: 16, bottom: 48 })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    ui.label(RichText::new(format!("Plot {n} series?")).size(carbon::HEADING));
                    ui.label("Each gets a plot of its own. Reading them all may take a while.");
                });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                let half = ((width - 1.0) / 2.0).floor();
                if ui.add(Button::secondary("Cancel").size(Size::Lg).width(half)).clicked() {
                    answer = Some(false);
                }
                let plot = Button::primary(format!("Plot all {n}")).size(Size::Lg).width(half);
                if ui.add(plot).clicked() {
                    answer = Some(true);
                }
            });
        });
    if answer.is_some() || modal.should_close() {
        if let Some(keys) = app.tree.confirm.take().filter(|_| answer == Some(true)) {
            app.act(Action::PlotAll(keys));
        }
    }
}

/// The search: Carbon's search field, the width of the panel and no more -- asked for more
/// than the panel has, it widened the panel a little with every key typed, until the plots
/// had no room left.
fn search_field(ui: &mut Ui, app: &mut App) {
    carbon::search(ui, &mut app.tree.search, "tree search", "Search: eng*temp, speed …", 32.0)
        .on_hover_text(
            "Wildcards: * any text, ? any one character.\n\
             Several words: a series must match all of them.",
        );
}

/// A Carbon dropdown with its label over it and its line under it.
fn dropdown(
    ui: &mut Ui,
    label: &str,
    id: &str,
    selected: String,
    width: f32,
    list: impl FnOnce(&mut Ui),
) {
    ui.label(carbon::key(ui, label));
    let shown = ui.scope(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(16.0, 7.0);
        carbon::combo(id).selected_text(selected).width(width).truncate().show_ui(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            list(ui);
        })
    });
    carbon::underline(ui, shown.inner.response.rect);
    ui.add_space(8.0);
}

fn options(ui: &mut Ui, app: &mut App) {
    let f = &mut app.tree.filters;
    let width = ui.available_width();
    ui.spacing_mut().item_spacing.y = 4.0;
    let label = match &f.unit {
        None => "Any unit".to_owned(),
        Some(u) if u.is_empty() => "(no unit)".to_owned(),
        Some(u) => u.clone(),
    };
    let units = &app.tree.units;
    dropdown(ui, "Unit", "unit filter", label, width, |ui| {
        carbon::option(ui, &mut f.unit, None, "Any unit");
        for (u, n) in units {
            let text = if u.is_empty() { "(no unit)".to_owned() } else { u.clone() };
            carbon::option(ui, &mut f.unit, Some(u.clone()), format!("{text}  ({n})"));
        }
    });
    // The physical quantity, as units.rs lists it: the six, Other and Unknown, the rest.
    let label = f.quantity.map_or("Any quantity", QuantityFilter::label).to_owned();
    dropdown(ui, "Quantity", "quantity filter", label, width, |ui| {
        carbon::option(ui, &mut f.quantity, None, "Any quantity");
        let any = Pattern::new("", false);
        units::quantity_options(ui, &any, &mut f.quantity, true);
    });
    let label = f
        .file
        .and_then(|id| app.files.iter().find(|x| x.id == id))
        .map_or_else(|| "All files".to_owned(), OpenFile::name);
    let files = &app.files;
    dropdown(ui, "File", "file filter", label, width, |ui| {
        carbon::option(ui, &mut f.file, None, "All files");
        for file in files {
            carbon::option(ui, &mut f.file, Some(file.id), file.name());
        }
    });
    carbon::checkbox(ui, &mut f.case_sensitive, "Match case");
    carbon::checkbox(ui, &mut f.search_comments, "Search comments and units too");
    carbon::checkbox(ui, &mut f.only_plotted, "Only plotted series");
    carbon::checkbox(ui, &mut f.only_unclear, "Only series whose time is unclear");
    carbon::checkbox(
        ui,
        &mut f.hide_unplottable,
        "Hide series that cannot be plotted (text, bytes)",
    );
    carbon::checkbox(ui, &mut f.hide_empty, "Hide empty series");
    let mut groups = !f.flat;
    carbon::checkbox(ui, &mut groups, "Show groups");
    f.flat = !groups;
    carbon::checkbox(ui, &mut f.sort_by_name, "Sort by name");
    ui.add_space(4.0);
    let reset = Button::ghost("Reset options").size(Size::Xs);
    if ui.add_enabled(*f != Filters::default(), reset).clicked() {
        *f = Filters::default();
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
            Rect::from_min_size(rect.min, Vec2::new(4.0, rect.height())),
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

/// The warning beside what has a time that was guessed, at `right`; where it begins.
fn warning(ui: &Ui, rect: Rect, right: f32) -> Rect {
    let r = Rect::from_center_size(egui::pos2(right - 8.0, rect.center().y), Vec2::splat(16.0));
    carbon::paint_warning(ui.painter(), r, carbon::of(ui));
    r
}

fn draw_row(ui: &mut Ui, app: &mut App, row: &Row, row_h: f32) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click_and_drag());
    match row {
        Row::File { file, shown, total, open } => {
            file_row(ui, app, rect, &response, *file, *shown, *total, *open)
        }
        Row::Group { file, group, depth, shown, open } => {
            group_row(ui, app, rect, &response, *file, *group, *depth, *shown, *open)
        }
        Row::Series { key, depth, hits } => {
            series_row(ui, app, rect, &response, *key, *depth, hits)
        }
        Row::Empty { searching, .. } => {
            let text = if *searching {
                "No series match the search and options"
            } else {
                "No time series in this file"
            };
            ui.painter().text(
                egui::pos2(rect.left() + 8.0 + 16.0 + 4.0 + 16.0 + 8.0, rect.center().y),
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
    response: &egui::Response,
    id: FileId,
    shown: usize,
    total: usize,
    open: bool,
) {
    let Some(file) = app.file(id) else { return };
    let t = carbon::of(ui);
    let selected = app.selection == Selection::File(id);
    row_background(ui, rect, selected, response.hovered());
    let h = rect.height();
    let mut x = rect.left() + 8.0;
    let arrow_rect = Rect::from_min_size(egui::pos2(x - 4.0, rect.top()), Vec2::new(24.0, h));
    x += 16.0 + 4.0;
    let badge_rect = Rect::from_min_size(egui::pos2(x, rect.center().y - 8.0), Vec2::splat(16.0));
    x += 16.0 + 8.0;

    // Right side, from the right edge in.
    let mut right = rect.right();
    let close_rect =
        Rect::from_min_max(egui::pos2(right - h, rect.top()), egui::pos2(right, rect.bottom()));
    right -= h + 4.0;
    let (tail, tail_colour) = match &file.status {
        Status::Opening => ("opening…".to_owned(), t.text_secondary),
        Status::Loading => ("reading…".to_owned(), t.text_secondary),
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
        ui.interact(r, ui.scope_id().with(("file warn", id)), Sense::hover()).on_hover_text(
            format!(
                "{unclear} series have a time that was guessed or is missing.\n\
             Select one to check it or to set it."
            ),
        );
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
    let name = file.name();
    let room = (right - x).max(10.0);
    let font = carbon::semibold(carbon::BODY);
    // While searching, a file with nothing found steps back.
    let ink = if shown == 0 && app.tree.searching() { t.text_disabled } else { t.text_primary };
    let shown_name = ui.ctx().fonts_mut(|f| {
        text::ellipsize_middle(&name, room, |s| {
            f.layout_no_wrap(s.to_owned(), font.clone(), ink).size().x
        })
    });
    ui.painter().text(egui::pos2(x, rect.center().y), Align2::LEFT_CENTER, shown_name, font, ink);

    let kind = file.format();
    let version = file.dataset.as_ref().and_then(|d| d.origin.format_version.clone());
    chrome::paint_badge(ui, badge_rect, kind);
    let (_, format_name) = chrome::badge(kind);
    let tooltip = {
        let mut t = format!("{}\n{}", file.path.display(), format_name);
        if let Some(v) = &version {
            t.push(' ');
            t.push_str(v);
        }
        if let Status::Failed(e) = &file.status {
            t.push_str(&format!("\n\nCould not open: {e}"));
        }
        t
    };
    let has_children = file.dataset.is_some();

    // The close button.
    let close =
        chrome::close_button(ui, close_rect, ui.scope_id().with(("close", id)), "Close the file");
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
    if response.double_clicked() && has_children {
        app.tree.toggle(Node::File(id), open);
    } else if response.clicked() {
        app.act(Action::Select(Selection::File(id)));
    }
    response.clone().on_hover_text(tooltip);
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
        format!("Decoded with {}.\nClick to load another DBC file.", names.join(", "))
    } else {
        "The file holds CAN frames: click to load a DBC file that decodes them.".to_owned()
    };
    if busy {
        hint = "Decoding the CAN frames…".to_owned();
    } else if !loaded && !file.embedded_dbcs.is_empty() {
        hint.push_str(match file.embedded_dbcs.len() {
            1 => "\nA DBC file is attached to it: select the file to apply it.",
            _ => "\nDBC files are attached to it: select the file to apply them.",
        });
    }
    response.on_hover_text(hint)
}

#[allow(clippy::too_many_arguments)]
fn group_row(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    response: &egui::Response,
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
    row_background(ui, rect, selected, response.hovered());
    let mut x = rect.left() + 8.0 + depth as f32 * INDENT;
    let arrow_rect =
        Rect::from_min_size(egui::pos2(x - 4.0, rect.top()), Vec2::new(24.0, rect.height()));
    x += 16.0 + 4.0;
    let icon = match g.kind {
        GroupKind::Bus => Some(Icon::ArrowsHorizontal),
        GroupKind::Message => Some(Icon::Email),
        _ => None,
    };
    if let Some(icon) = icon {
        let r = Rect::from_min_size(egui::pos2(x, rect.center().y - 8.0), Vec2::splat(16.0));
        carbon::paint_icon(ui.painter(), r, icon, t.icon_secondary);
        x += 16.0 + 8.0;
    }
    let count = shown.to_string();
    let count_galley =
        ui.painter().layout_no_wrap(count, carbon::mono(carbon::LABEL), t.text_secondary);
    let right = rect.right() - 28.0 - count_galley.size().x;
    ui.painter().galley(
        egui::pos2(right, rect.center().y - count_galley.size().y / 2.0),
        count_galley,
        t.text_secondary,
    );
    let mut job = LayoutJob::single_section(
        g.name.clone(),
        TextFormat::simple(carbon::sans(carbon::BODY), t.text_primary),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - x - 8.0).max(10.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let at = egui::pos2(x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, t.text_primary);
    if arrow(ui, arrow_rect, open, ui.scope_id().with(("group arrow", file, group.0))) {
        app.tree.toggle(Node::Group(file, group), open);
        return;
    }
    if response.double_clicked() {
        app.tree.toggle(Node::Group(file, group), open);
    } else if response.clicked() {
        app.act(Action::Select(Selection::Group(file, group)));
    }
    if let Some(c) = &g.comment {
        response.clone().on_hover_text(c);
    }
}

fn series_row(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    response: &egui::Response,
    key: SeriesKey,
    depth: usize,
    hits: &[Range<usize>],
) {
    let Some(ds) = app.dataset(key.file).cloned() else { return };
    let Some(s) = ds.series(key.series) else { return };
    let t = carbon::of(ui);
    let plotted = app.pane.model.contains(key);
    let plottable = s.dtype.is_plottable();
    let selected = app.selection == Selection::Series(key);
    row_background(ui, rect, selected, response.hovered());
    let mut x = rect.left() + 8.0 + depth as f32 * INDENT;

    // The tick box: Carbon's checkbox.
    let box_rect = Rect::from_min_size(egui::pos2(x, rect.center().y - 8.0), Vec2::splat(16.0));
    let tick = ui.interact(
        box_rect.expand(4.0),
        ui.scope_id().with(("tick", key.file, key.series.0)),
        if plottable { Sense::click() } else { Sense::hover() },
    );
    if tick.hovered() && plottable {
        ui.painter().rect_filled(box_rect.expand(4.0), 0.0, t.background_hover);
    }
    carbon::paint_checkbox(ui.painter(), t, box_rect, plotted, plottable);
    if tick.clicked() {
        app.act(Action::Toggle(key));
    }
    let tick = if plottable {
        tick.on_hover_text(if plotted { "Remove from the plot" } else { "Plot" })
    } else {
        tick.on_hover_text(format!("{} values cannot be plotted", s.dtype))
    };
    let _ = tick;
    x += 16.0 + 8.0;

    // The colour it is drawn in, while it is.
    if plotted {
        if let Some(c) = app.colour_of(key) {
            ui.painter().circle_filled(egui::pos2(x + 4.0, rect.center().y), 4.0, c);
        }
        x += 8.0 + 8.0;
    }

    // The warning at the right when its time is a guess.
    let tb = ds.time_base(s.time_base);
    let unclear = tb.is_some_and(|t| t.confidence.needs_attention());
    let mut right = rect.right() - 8.0;
    if unclear {
        right = warning(ui, rect, right).left() - 8.0;
    }

    // The name with what the search matched highlighted, then the unit.
    let font = carbon::sans(carbon::BODY);
    let text_colour = if plottable { t.text_primary } else { t.text_disabled };
    let mut job = LayoutJob::default();
    let mut at = 0;
    for h in hits {
        if h.start > at {
            job.append(&s.name[at..h.start], 0.0, TextFormat::simple(font.clone(), text_colour));
        }
        job.append(
            &s.name[h.start..h.end],
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: t.text_primary,
                background: t.highlight,
                ..Default::default()
            },
        );
        at = h.end;
    }
    if at < s.name.len() {
        job.append(&s.name[at..], 0.0, TextFormat::simple(font.clone(), text_colour));
    }
    // The unit shown is the one in force: the file's, or the one assigned to it here.
    let assigned_unit = app.unit_of(key);
    let unit = assigned_unit.label();
    if !unit.is_empty() {
        job.append(unit, 8.0, TextFormat::simple(carbon::sans(carbon::LABEL), t.text_secondary));
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(10.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(
        egui::pos2(x, rect.center().y - galley.size().y / 2.0),
        galley,
        text_colour,
    );

    if response.double_clicked() && plottable {
        app.act(Action::Toggle(key));
    } else if response.clicked() {
        app.act(Action::Select(Selection::Series(key)));
    }
    if response.drag_started() && plottable {
        app.pane.start_drag(Dragged::Series(key), s.label(), app.colour_of(key));
    }
    if !response.dragged() {
        let unit = app.unit_of(key).label().to_owned();
        response.clone().on_hover_ui(|ui| series_tooltip(ui, &ds, s, unclear, &unit));
    }
}

fn series_tooltip(ui: &mut Ui, ds: &Dataset, s: &SeriesInfo, unclear: bool, unit: &str) {
    let t = carbon::of(ui);
    ui.label(RichText::new(&s.name).font(carbon::semibold(carbon::BODY)));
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
    let facts = format!(
        "{} · {} samples{}",
        s.dtype,
        s.len,
        if unit.is_empty() { String::new() } else { format!(" · {unit}") }
    );
    ui.label(carbon::numbers_in(&facts, carbon::BODY, t.text_primary));
    if let Some(c) = &s.comment {
        ui.label(c);
    }
    if unclear {
        if let Some(tb) = ds.time_base(s.time_base) {
            carbon::warning_label(
                ui,
                RichText::new(tb.note.as_deref().unwrap_or("The time is a guess"))
                    .color(t.text_warning),
            );
        }
    }
    let hint = if !s.dtype.is_plottable() {
        "Not plottable; select it to see its details."
    } else {
        "Tick or double-click to plot · drag into the plot pane"
    };
    ui.label(carbon::key(ui, hint));
}
