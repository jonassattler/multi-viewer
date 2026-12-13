//! The left panel: every opened file and its series, a search over them, and the boxes
//! that put a series into the plot. A file with CAN frames has a DBC button beside its name,
//! green once a DBC decodes them.
//!
//! The tree is flattened into rows, rebuilt only when what they depend on changes, and drawn
//! with `show_rows`, so a file of tens of thousands of channels scrolls as fast as one of
//! ten.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::ops::Range;

use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, FontId, Rect, Sense, Stroke, Ui, Vec2};
use tsmodel::{Dataset, GroupId, GroupKind, SeriesId, SeriesInfo, Unit};

use crate::app::{Action, App, Selection};
use crate::chrome;
use crate::files::{FileId, OpenFile, SeriesKey, Status};
use crate::layout::Dragged;
use crate::search::Pattern;
use crate::text;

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

    /// Rebuild the rows if anything they depend on changed.
    pub fn refresh(&mut self, app_files: &[OpenFile], plotted: &[SeriesKey], generation: u64) {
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
        let key = h.finish();
        if self.built_for == Some(key) {
            return;
        }
        self.built_for = Some(key);
        self.build(app_files, plotted);
    }

    fn build(&mut self, files: &[OpenFile], plotted: &[SeriesKey]) {
        let pattern = Pattern::new(&self.search, self.filters.case_sensitive);
        let searching = !pattern.is_empty() || self.filters.narrows();
        let f = &self.filters;

        // Units over every file, for the filter's list.
        let mut units: BTreeMap<String, usize> = BTreeMap::new();
        for ds in files.iter().filter_map(|f| f.dataset.as_ref()) {
            for s in &ds.series {
                *units.entry(unit_key(&s.unit)).or_default() += 1;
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
                    if let Some(h) = matches(&pattern, f, ds, s, file.id, plotted) {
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
fn matches(
    pattern: &Pattern,
    f: &Filters,
    ds: &Dataset,
    s: &SeriesInfo,
    file: FileId,
    plotted: &[SeriesKey],
) -> Option<Vec<Range<usize>>> {
    if f.unit.as_ref().is_some_and(|u| *u != unit_key(&s.unit)) {
        return None;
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

pub fn show(ui: &mut Ui, app: &mut App) {
    ui.add_space(4.0);
    search_field(ui, app);
    egui::CollapsingHeader::new("Additional options")
        .id_salt("tree options")
        .show(ui, |ui| options(ui, app));
    ui.add_space(2.0);

    let plotted: Vec<SeriesKey> = app.pane.model.plotted().collect();
    app.tree.refresh(&app.files, &plotted, app.generation);

    egui::Panel::bottom("tree bottom").show(ui, |ui| {
        ui.add_space(4.0);
        if app.tree.searching() {
            let total: usize =
                app.files.iter().filter_map(|f| f.dataset.as_ref()).map(|d| d.series.len()).sum();
            ui.weak(format!("{} of {} series", app.tree.matches, total));
        }
        ui.horizontal(|ui| {
            let any = !plotted.is_empty();
            if ui
                .add_enabled(any, egui::Button::new("Remove All"))
                .on_hover_text("Untick every time series: the plot pane is emptied")
                .clicked()
            {
                app.act(Action::RemoveAll);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                select_all_button(ui, app, &plotted);
            });
        });
        ui.add_space(2.0);
    });
    confirm_select_all(ui, app);

    if app.files.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.weak("No files open.");
            if ui.link("Open files…").clicked() {
                app.act(Action::OpenDialog);
            }
            ui.weak("or drop them onto the window");
        });
        return;
    }

    let row_h = ui.spacing().interact_size.y.max(20.0);
    let rows = std::mem::take(&mut app.tree.rows);
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("tree rows").show_rows(
        ui,
        row_h,
        rows.len(),
        |ui, range| {
            for row in &rows[range] {
                draw_row(ui, app, row, row_h);
            }
        },
    );
    app.tree.rows = rows;
}

/// What Select All would plot now: what the search and options show, less what is plotted.
pub fn select_all(app: &App) -> Vec<SeriesKey> {
    let plotted: std::collections::HashSet<SeriesKey> = app.pane.model.plotted().collect();
    app.tree.selectable.iter().copied().filter(|k| !plotted.contains(k)).collect()
}

/// Select All: tick every series listed -- with a search, every one found.
fn select_all_button(ui: &mut Ui, app: &mut App, plotted: &[SeriesKey]) {
    let any = app.tree.selectable.iter().any(|k| !plotted.contains(k));
    let what = if app.tree.searching() { "series found" } else { "series" };
    let response = ui
        .add_enabled(any, egui::Button::new("Select All"))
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

/// Before Select All plots many series: whether it should.
fn confirm_select_all(ui: &mut Ui, app: &mut App) {
    let Some(n) = app.tree.confirm.as_ref().map(Vec::len) else { return };
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("select all")).show(ui.ctx(), |ui| {
        ui.set_max_width(320.0);
        ui.heading(format!("Plot {n} series?"));
        ui.label("Each gets a plot of its own. Reading them all may take a while.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button(format!("Plot all {n}")).clicked() {
                answer = Some(true);
            }
            if ui.button("Cancel").clicked() {
                answer = Some(false);
            }
        });
    });
    if answer.is_some() || modal.should_close() {
        if let Some(keys) = app.tree.confirm.take().filter(|_| answer == Some(true)) {
            app.act(Action::PlotAll(keys));
        }
    }
}

/// The search box, and 🗙 to clear it. The box takes the width the button leaves, and no
/// more: asked for more than the panel has, it widened the panel a little with every key
/// typed, until the plots had no room left.
fn search_field(ui: &mut Ui, app: &mut App) {
    let height = ui.spacing().interact_size.y;
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            if !app.tree.search.is_empty()
                && ui.small_button("🗙").on_hover_text("Clear the search").clicked()
            {
                app.tree.search.clear();
            }
            // An id of its own: the 🗙 put before it must not change it, or it loses focus.
            let edit = egui::TextEdit::singleline(&mut app.tree.search)
                .id_salt("tree search")
                .hint_text("🔍 Search: eng*temp, speed …")
                .desired_width(f32::INFINITY);
            ui.add(edit).on_hover_text(
                "Wildcards: * any text, ? any one character.\n\
                 Several words: a series must match all of them.",
            );
        },
    );
}

fn options(ui: &mut Ui, app: &mut App) {
    let f = &mut app.tree.filters;
    // Measured before the grid: inside it, the width left grows with what is put in it.
    let combo_w = (ui.available_width() - 48.0).max(100.0);
    egui::Grid::new("filter grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        ui.label("Unit");
        let label = match &f.unit {
            None => "Any unit".to_owned(),
            Some(u) if u.is_empty() => "(no unit)".to_owned(),
            Some(u) => u.clone(),
        };
        egui::ComboBox::from_id_salt("unit filter")
            .selected_text(label)
            .width(combo_w)
            .truncate()
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut f.unit, None, "Any unit");
                for (u, n) in &app.tree.units {
                    let text = if u.is_empty() { "(no unit)".to_owned() } else { u.clone() };
                    ui.selectable_value(&mut f.unit, Some(u.clone()), format!("{text}  ({n})"));
                }
            });
        ui.end_row();
        ui.label("File");
        let label = f
            .file
            .and_then(|id| app.files.iter().find(|x| x.id == id))
            .map_or_else(|| "All files".to_owned(), OpenFile::name);
        egui::ComboBox::from_id_salt("file filter")
            .selected_text(label)
            .width(combo_w)
            .truncate()
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut f.file, None, "All files");
                for file in &app.files {
                    ui.selectable_value(&mut f.file, Some(file.id), file.name());
                }
            });
        ui.end_row();
    });
    ui.checkbox(&mut f.case_sensitive, "Match case");
    ui.checkbox(&mut f.search_comments, "Search comments and units too");
    ui.checkbox(&mut f.only_plotted, "Only plotted series");
    ui.checkbox(&mut f.only_unclear, format!("Only series whose time is unclear {}", chrome::WARN));
    ui.checkbox(&mut f.hide_unplottable, "Hide series that cannot be plotted (text, bytes)");
    ui.checkbox(&mut f.hide_empty, "Hide empty series");
    let mut groups = !f.flat;
    ui.checkbox(&mut groups, "Show groups");
    f.flat = !groups;
    ui.checkbox(&mut f.sort_by_name, "Sort by name");
    if ui.add_enabled(*f != Filters::default(), egui::Button::new("Reset options")).clicked() {
        *f = Filters::default();
    }
}

fn row_background(ui: &Ui, rect: Rect, selected: bool, hovered: bool) {
    if selected {
        ui.painter().rect_filled(rect, 2.0, ui.visuals().selection.bg_fill.gamma_multiply(0.6));
    } else if hovered {
        ui.painter().rect_filled(rect, 2.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
}

/// The ▶/▼ of a header; whether it was clicked.
fn arrow(ui: &mut Ui, rect: Rect, open: bool, id: egui::Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());
    let colour = if response.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    let c = rect.center();
    let s = 3.5;
    let points = if open {
        vec![c + Vec2::new(-s, -s * 0.6), c + Vec2::new(s, -s * 0.6), c + Vec2::new(0.0, s * 0.8)]
    } else {
        vec![c + Vec2::new(-s * 0.6, -s), c + Vec2::new(-s * 0.6, s), c + Vec2::new(s * 0.8, 0.0)]
    };
    ui.painter().add(egui::Shape::convex_polygon(points, colour, Stroke::NONE));
    response.clicked()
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
                egui::pos2(rect.left() + 2.0 + 14.0 + 18.0, rect.center().y),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(12.0),
                ui.visuals().weak_text_color(),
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
    let selected = app.selection == Selection::File(id);
    row_background(ui, rect, selected, response.hovered());
    let h = rect.height();
    let mut x = rect.left() + 2.0;
    let arrow_rect = Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(16.0, h));
    x += 18.0;
    let badge_rect =
        Rect::from_center_size(egui::pos2(x + 8.0, rect.center().y), Vec2::splat(15.0));
    x += 21.0;

    // Right side, from the right edge in.
    let mut right = rect.right() - 2.0;
    let close_rect =
        Rect::from_min_max(egui::pos2(right - 16.0, rect.top()), egui::pos2(right, rect.bottom()));
    right -= 20.0;
    let font = FontId::proportional(12.5);
    let weak = ui.visuals().weak_text_color();
    let status_text = match &file.status {
        Status::Opening => Some(("opening…".to_owned(), weak)),
        Status::Loading => Some(("reading…".to_owned(), weak)),
        Status::Failed(_) => Some(("failed".to_owned(), ui.visuals().error_fg_color)),
        Status::Ready => None,
    };
    let count = if app.tree.searching() { format!("{shown}/{total}") } else { total.to_string() };
    let tail = status_text.clone().unwrap_or((count, weak));
    let tail_galley = ui.painter().layout_no_wrap(tail.0.clone(), font.clone(), tail.1);
    right -= tail_galley.size().x;
    ui.painter().galley(
        egui::pos2(right, rect.center().y - tail_galley.size().y / 2.0),
        tail_galley,
        tail.1,
    );
    right -= 6.0;
    let unclear = file.unclear;
    if unclear > 0 {
        let r = Rect::from_min_max(
            egui::pos2(right - 14.0, rect.top()),
            egui::pos2(right, rect.bottom()),
        );
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            chrome::WARN,
            font.clone(),
            chrome::warn_colour(ui),
        );
        ui.interact(r, ui.scope_id().with(("file warn", id)), Sense::hover()).on_hover_text(
            format!(
                "{unclear} series have a time that was guessed or is missing.\n\
             Select one to check it or to set it."
            ),
        );
        right -= 18.0;
    }

    // Where a DBC can decode the file's CAN frames: its button, at the end of the name.
    let dbc = file.has_can.then(|| {
        let galley =
            ui.painter().layout_no_wrap("DBC".to_owned(), FontId::proportional(10.5), weak);
        let w = galley.size().x + 10.0;
        let r = Rect::from_center_size(
            egui::pos2(right - w / 2.0, rect.center().y),
            Vec2::new(w, (h - 6.0).clamp(12.0, 16.0)),
        );
        right -= w + 6.0;
        r
    });

    // The name, cut in the middle to fit what is left.
    let name = file.name();
    let room = (right - x).max(10.0);
    // While searching, a file with nothing found steps back.
    let strong = if shown == 0 && app.tree.searching() {
        ui.visuals().weak_text_color()
    } else {
        ui.visuals().strong_text_color()
    };
    let shown_name = ui.ctx().fonts_mut(|f| {
        text::ellipsize_middle(&name, room, |s| {
            f.layout_no_wrap(s.to_owned(), font.clone(), strong).size().x
        })
    });
    ui.painter().text(
        egui::pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        shown_name,
        font.clone(),
        strong,
    );

    let kind = file.format();
    let version = file.dataset.as_ref().and_then(|d| d.origin.format_version.clone());
    chrome::paint_badge(ui, badge_rect, kind);
    let (_, _, format_name) = chrome::badge_style(kind);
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

/// The DBC button of a file with CAN frames: green once a DBC decodes them; a click asks for
/// a DBC file to decode them with.
fn dbc_button(ui: &mut Ui, file: &OpenFile, rect: Rect) -> egui::Response {
    let busy = file.dbc_busy;
    let sense = if busy { Sense::hover() } else { Sense::click() };
    let response = ui.interact(rect, ui.scope_id().with(("dbc", file.id)), sense);
    let visuals = ui.visuals();
    let loaded = !file.dbcs.is_empty();
    let (fill, stroke, ink) = if loaded {
        let green = DBC_GREEN;
        let fill = if response.hovered() { green.gamma_multiply(0.85) } else { green };
        (fill, Stroke::NONE, egui::Color32::WHITE)
    } else {
        let w =
            if response.hovered() { &visuals.widgets.hovered } else { &visuals.widgets.inactive };
        (w.weak_bg_fill, w.bg_stroke, w.fg_stroke.color)
    };
    ui.painter().rect(rect, 3.0, fill, stroke, egui::StrokeKind::Inside);
    let text = if busy { "…" } else { "DBC" };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(10.5), ink);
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

/// The DBC button's colour once a DBC is loaded.
const DBC_GREEN: egui::Color32 = egui::Color32::from_rgb(0x2e, 0x9e, 0x5b);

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
    let selected = app.selection == Selection::Group(file, group);
    row_background(ui, rect, selected, response.hovered());
    let x = rect.left() + 2.0 + depth as f32 * 14.0;
    let arrow_rect = Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(16.0, rect.height()));
    let font = FontId::proportional(12.5);
    let icon = match g.kind {
        GroupKind::Bus => "↔ ",
        GroupKind::Message => "✉ ",
        _ => "",
    };
    let count = shown.to_string();
    let weak = ui.visuals().weak_text_color();
    let count_galley = ui.painter().layout_no_wrap(count, font.clone(), weak);
    let right = rect.right() - 22.0 - count_galley.size().x;
    ui.painter().galley(
        egui::pos2(right, rect.center().y - count_galley.size().y / 2.0),
        count_galley,
        weak,
    );
    let mut job = LayoutJob::single_section(
        format!("{icon}{}", g.name),
        TextFormat::simple(font, ui.visuals().text_color()),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - x - 24.0).max(10.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let at = egui::pos2(x + 18.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, ui.visuals().text_color());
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
    let plotted = app.pane.model.contains(key);
    let plottable = s.dtype.is_plottable();
    let selected = app.selection == Selection::Series(key);
    row_background(ui, rect, selected, response.hovered());
    let mut x = rect.left() + 2.0 + depth as f32 * 14.0;

    // The tick box.
    let box_rect = Rect::from_center_size(egui::pos2(x + 8.0, rect.center().y), Vec2::splat(13.0));
    let tick = ui.interact(
        box_rect.expand(3.0),
        ui.scope_id().with(("tick", key.file, key.series.0)),
        if plottable { Sense::click() } else { Sense::hover() },
    );
    let visuals = if plottable {
        ui.style().interact_selectable(&tick, plotted)
    } else {
        ui.visuals().widgets.noninteractive
    };
    ui.painter().rect(box_rect, 2.0, visuals.bg_fill, visuals.bg_stroke, egui::StrokeKind::Inside);
    if plotted {
        let c = box_rect.center();
        let colour = visuals.fg_stroke.color;
        ui.painter().line(
            vec![c + Vec2::new(-3.5, 0.0), c + Vec2::new(-1.0, 3.0), c + Vec2::new(4.0, -3.5)],
            Stroke::new(1.6, colour),
        );
    }
    if tick.clicked() {
        app.act(Action::Toggle(key));
    }
    let tick = if plottable {
        tick.on_hover_text(if plotted { "Remove from the plot" } else { "Plot" })
    } else {
        tick.on_hover_text(format!("{} values cannot be plotted", s.dtype))
    };
    let _ = tick;
    x += 20.0;

    // The colour it is drawn in, while it is.
    if plotted {
        if let Some(c) = app.colour_of(key) {
            ui.painter().circle_filled(egui::pos2(x + 4.0, rect.center().y), 4.0, c);
        }
        x += 12.0;
    }

    // ⚠ at the right when its time is a guess.
    let tb = ds.time_base(s.time_base);
    let unclear = tb.is_some_and(|t| t.confidence.needs_attention());
    let mut right = rect.right() - 4.0;
    let font = FontId::proportional(12.5);
    if unclear {
        let r = Rect::from_min_max(
            egui::pos2(right - 14.0, rect.top()),
            egui::pos2(right, rect.bottom()),
        );
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            chrome::WARN,
            font.clone(),
            chrome::warn_colour(ui),
        );
        right -= 18.0;
    }

    // The name with what the search matched highlighted, then the unit.
    let text_colour =
        if plottable { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    let strong = ui.visuals().strong_text_color();
    let mark = ui.visuals().selection.bg_fill.gamma_multiply(0.9);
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
                color: strong,
                background: mark,
                ..Default::default()
            },
        );
        at = h.end;
    }
    if at < s.name.len() {
        job.append(&s.name[at..], 0.0, TextFormat::simple(font.clone(), text_colour));
    }
    let unit = s.unit.label();
    if !unit.is_empty() {
        job.append(
            &format!("  {unit}"),
            0.0,
            TextFormat::simple(font.clone(), ui.visuals().weak_text_color()),
        );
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
        response.clone().on_hover_ui(|ui| series_tooltip(ui, &ds, s, unclear));
    }
}

fn series_tooltip(ui: &mut Ui, ds: &Dataset, s: &SeriesInfo, unclear: bool) {
    ui.strong(&s.name);
    let mut path = Vec::new();
    let mut g = s.group;
    while let Some(id) = g {
        let Some(group) = ds.group(id) else { break };
        path.push(group.name.clone());
        g = group.parent;
    }
    path.reverse();
    if !path.is_empty() {
        ui.weak(path.join(" › "));
    }
    let unit = s.unit.label();
    ui.label(format!(
        "{} · {} samples{}",
        s.dtype,
        s.len,
        if unit.is_empty() { String::new() } else { format!(" · {unit}") }
    ));
    if let Some(c) = &s.comment {
        ui.label(c);
    }
    if unclear {
        if let Some(tb) = ds.time_base(s.time_base) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{} {}", chrome::WARN, tb.note.as_deref().unwrap_or("The time is a guess")),
            );
        }
    }
    if !s.dtype.is_plottable() {
        ui.weak("Not plottable; select it to see its details.");
    } else {
        ui.weak("Tick or double-click to plot · drag into the plot pane");
    }
}
