//! The right panel: what is selected on the left, in detail. For a series, under its name:
//! the transform of its plot ("Transform Data": shift, offset, scale), everything known about
//! it ("Information"), and what is wrong with it or missing ("Issues", only when something is:
//! a time the file left unclear, and the editor that sets it; why a script made nothing; where
//! it was recorded, once there is a map to show that on; the unit the file does not give, to be
//! assigned). For a file, its header, its warnings, DBC
//! decoding and the layout of tables.
//!
//! The button at the end of the first line collapses the panel to a bar with the one that opens
//! it, at the same place: in the corner of the window, or beside the AI Chat while that is open.
//! Where there is not the room for both, it is collapsed for the chat (see [`crate::sides`]).
//!
//! The name stays at the top whatever the panel's height; what is under it scrolls. A series'
//! Transform Data and Information scroll apart: when they do not fit, the Information gives
//! up its room first, and Transform Data scrolls only once the Information is down to
//! [`INFO_LEAST`].

use std::sync::Arc;

use egui::{RichText, Ui, WidgetText};

use crate::carbon::{self, Button, Hint, Icon, Severity, Size};
use crate::tr;
use tsmodel::{
    meta::format_utc_ns, Confidence, Data, Dataset, GroupId, Item, MetaValue, Metadata, Quantity,
    SeriesId, SeriesInfo, TimeBase, TimeKind, TimeOverride, UcumStatus, Values,
};

use crate::app::{groups_to, Action, App, Selection, Transform};
use crate::files::{DbcSource, FileId, FileKind, OpenFile, SeriesKey, Status};
use crate::geo::{dialog, distance};
use crate::highlights::Listed;
use crate::names::{Name, Named, WITHIN};
use crate::post::{Failure, MadeOf, ScriptKind};
use crate::sides::Gives;
use crate::text;
use crate::tree::inverted::{Called, Picked};
use crate::units;

/// What the time-base editor holds between frames.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeEdit {
    pub from: TimeFrom,
    pub start: f64,
    pub step: f64,
    /// What counts the samples; None is their number.
    pub index: Option<SeriesId>,
    pub series: Option<SeriesId>,
}

/// What a time that is set by hand is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeFrom {
    /// Where it begins, and a step for every sample.
    Start,
    /// An index, which may leave some out, times a step.
    Index,
    /// The values of another series.
    Series,
}

/// What the editor of a table's layout holds between frames.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct LayoutEdit {
    pub long: bool,
    pub time: String,
    pub name: String,
    pub value: String,
    pub unit: String,
}

/// The least height the Information keeps before Transform Data scrolls too.
pub const INFO_LEAST: f32 = 72.0;

/// The size of what the panel says: a size under Carbon's `body-compact-01`, for a panel
/// that is read like a table.
const VALUE: f32 = 13.0;

/// Where a series' parts were drawn last frame, for the tests: its name, and for Transform
/// Data and Information what their scroll areas show and how tall what is in them is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drawn {
    pub title: Option<egui::Rect>,
    pub transform: Option<(egui::Rect, f32)>,
    pub information: Option<(egui::Rect, f32)>,
    /// The first line, as wide as the panel's content.
    pub head: Option<egui::Rect>,
    /// The button that collapses the panel, or opens it again.
    pub collapse: Option<egui::Rect>,
    /// What is folded: Post processing, Time and Metadata; their rows, and whether each is open.
    pub folds: [Option<(egui::Rect, bool)>; 3],
    /// And where it was recorded.
    pub position: Option<(egui::Rect, bool)>,
    /// What a highlight script found: the row, and the list while it is open.
    pub highlights: Option<(egui::Rect, Option<egui::Rect>)>,
    /// How far what is in it reaches past its width, where it is cut off.
    pub over: f32,
    /// What sets Shift, Offset and Scale back, and whether there is something to set back.
    pub resets: [Option<(egui::Rect, bool)>; 3],
    /// The tick of "Convert to", and whether it can be set.
    pub convert: Option<(egui::Rect, bool)>,
    /// The Issues' assignment of a unit: the quantity, and the button that assigns it.
    pub assign: Option<(egui::Rect, egui::Rect)>,
    /// The Python source of what a script made.
    pub source: Option<egui::Rect>,
    /// The field with the alias of the file or the series.
    pub alias: Option<egui::Rect>,
    /// The AI label of what is selected, where that has one.
    pub ai: Option<egui::Rect>,
    /// What sets the time.
    pub time: TimeDrawn,
}

/// Where the parts of the editor of a time are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimeDrawn {
    /// Its ways: a start and a step, an index, and another series.
    pub from: [Option<egui::Rect>; 3],
    /// The list of what may be the index.
    pub index: Option<egui::Rect>,
    pub apply: Option<egui::Rect>,
}

/// What is counted over every series of a file for what is selected. Kept until something else
/// is, or the file changes: there may be hundreds of thousands, too many for every frame.
#[derive(Default)]
pub struct Counted {
    of: Option<(Selection, u64)>,
    /// Of a group, the series in it, and those of them that can be plotted and are not a time.
    series: usize,
    members: Arc<Vec<SeriesKey>>,
    /// Of a series, how many share its time, and those that could be that time.
    sharing: usize,
    candidates: Arc<Vec<SeriesId>>,
    /// Those of them that could count its samples.
    indices: Arc<Vec<SeriesId>>,
}

/// Count again if what is selected, or any file, is not what it was.
fn count(app: &mut App) {
    let now = Some((app.selection, app.generation));
    if app.counted.of == now {
        return;
    }
    let mut counted = Counted { of: now, ..Counted::default() };
    match app.selection {
        Selection::Group(file, group) => {
            let Some(ds) = app.dataset(file) else { return };
            let within = || ds.series.iter().filter(|s| s.group == Some(group));
            counted.series = within().count();
            let members = within().filter(|s| s.dtype.is_plottable() && !s.is_master);
            counted.members = Arc::new(members.map(|s| SeriesKey { file, series: s.id }).collect());
        }
        Selection::Series(key) => {
            let Some(ds) = app.dataset(key.file) else { return };
            let Some(s) = ds.series(key.series) else { return };
            counted.sharing = ds.users_of(s.time_base);
            let candidates = ds.time_candidates(s.time_base).into_iter();
            let candidates = candidates.filter(|c| *c != key.series || counted.sharing > 1);
            counted.candidates = Arc::new(candidates.collect());
            let indices = ds.index_candidates(s.time_base).into_iter();
            counted.indices = Arc::new(indices.filter(|c| *c != key.series).collect());
        }
        Selection::File(_) | Selection::None => {}
    }
    app.counted = counted;
}

/// The panel's margins at the left and the right, while it is open, and at its foot.
pub const MARGIN: f32 = 12.0;
pub const FOOT: f32 = 8.0;
/// The panel while it is collapsed: as wide as the button on it.
pub const COLLAPSED_W: f32 = carbon::HEAD_H;

/// The panel collapsed: a bar with the button that opens it.
pub fn collapsed(ui: &mut Ui, app: &mut App) {
    app.inspector = Drawn::default();
    app.geo.last.panel = None;
    let bar = ui.available_rect_before_wrap();
    let head = egui::Rect::from_min_size(bar.min, egui::vec2(bar.width(), carbon::HEAD_H));
    app.inspector.head = Some(head);
    carbon::head_line(ui, head);
    collapse_button(ui, app, head, false);
    line_at_left(ui, bar.with_max_y(bar.bottom() + FOOT));
}

/// The line between the panel, whose `ground` this is, and what is at its left.
fn line_at_left(ui: &Ui, ground: egui::Rect) {
    let line = egui::Stroke::new(1.0, carbon::of(ui).border_subtle_00);
    ui.painter().vline(ground.left() + 0.5, ground.y_range(), line);
}

/// The button at the end of `head`, the first line, that collapses the panel while it is `open`,
/// and opens it while not. The line ends at the same place either way, so the button stays under
/// the pointer that clicked it. Where it is.
fn collapse_button(ui: &mut Ui, app: &mut App, head: egui::Rect, open: bool) -> egui::Rect {
    let rect = head.with_min_x(head.right() - head.height());
    let (icon, hint) = match (open, app.sides.gives) {
        (true, _) => (Icon::RightPanelClose, tr!("info-collapse")),
        (false, Gives::Way) => (Icon::RightPanelOpen, tr!("info-open-beside")),
        (false, _) => (Icon::RightPanelOpen, tr!("info-open")),
    };
    let button = carbon::icon_button_at(ui, rect, egui::Id::unique("collapse the panel"), icon);
    app.inspector.collapse = Some(rect);
    if button.hint(hint).clicked() {
        app.act(Action::CollapseInfo(open));
    }
    rect
}

/// The panel's first line: what is selected, cut in the middle if it is too long, and at its right
/// the AI label where an AI had a part in it, and the button that collapses the panel.
fn title(ui: &mut Ui, app: &mut App, name: &Name) -> egui::Response {
    let row = ui.available_rect_before_wrap();
    let row = egui::Rect::from_min_size(row.min, egui::vec2(row.width(), carbon::HEAD_H));
    let head = row.expand2(egui::vec2(MARGIN, 0.0));
    carbon::head_line(ui, head);
    let button = collapse_button(ui, app, head, true);

    let by_ai = selected_by_ai(app);
    let label = egui::Rect::from_center_size(
        egui::pos2(button.left() - 4.0 - carbon::AI_XS / 2.0, row.center().y),
        egui::Vec2::splat(carbon::AI_XS),
    );
    if let Some(key) = by_ai {
        let mut acts = Vec::new();
        crate::ai::label::label_of(ui, app, key, label, &mut acts);
        acts.into_iter().for_each(|act| app.act(act));
        app.inspector.ai = Some(label);
    }

    // Carbon's `heading-02`.
    let font = carbon::semibold(16.0);
    let bare = by_ai.map(|_| name.clone().without_ai());
    let name = bare.as_ref().unwrap_or(name);
    let end = if by_ai.is_some() { label.left() } else { button.left() };
    let room = (end - 8.0 - row.left()).max(40.0);
    let shown = name.fitted(ui.ctx(), &font, room);
    let cut = shown != *name;
    let ground = carbon::of(ui).background;
    let shown = shown.job_on(&font, egui::Color32::PLACEHOLDER, ground);
    let middle = egui::Layout::left_to_right(egui::Align::Center);
    let mut at = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(middle));
    let label = at.add(egui::Label::new(shown).extend());
    let label = if cut { label.hint(name.clone()) } else { label };
    ui.advance_cursor_after_rect(row);
    ui.add_space(4.0);
    (app.inspector.head, app.inspector.title) = (Some(row), Some(label.rect));
    label
}

/// The result that is selected, or that what is selected belongs to, if an AI had a part in it.
fn selected_by_ai(app: &App) -> Option<SeriesKey> {
    let file = match app.selection {
        Selection::Series(key) => key.file,
        Selection::File(file) | Selection::Group(file, _) => file,
        Selection::None => return None,
    };
    app.result(file).filter(|d| app.is_by_ai(d.id)).map(|d| d.key())
}

/// Whether the panel is about what an AI had a part in, and looks as Carbon has that.
fn is_about_ai(app: &App) -> bool {
    selected_by_ai(app).is_some()
}

/// The panel. It is as wide as the user made it, whatever is in it: what is in it is laid out in
/// that width on its own, and what did not keep to it would be cut off, not make the panel wider.
pub fn show(ui: &mut Ui, app: &mut App) {
    app.inspector = Drawn::default();
    app.geo.last.panel = None;
    count(app);
    let full = ui.available_rect_before_wrap();
    let t = carbon::of(ui);
    // Over the margins of the panel, too.
    let ground = full.expand2(egui::vec2(MARGIN, 0.0)).with_max_y(full.bottom() + FOOT);
    let ai = is_about_ai(app);
    if ai {
        carbon::ai_panel(ui.painter(), t, ground, t.background);
    } else {
        // Where that has its line, so that nothing moves from the one to the other.
        line_at_left(ui, ground);
    }
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(full).id_salt("details"));
    details(&mut inside, app);
    if ai {
        // The chat beside it has a line there.
        carbon::ai_outline(ui.painter(), t, ground, !app.settings.chat_open);
    }
    app.inspector.over = inside.min_rect().right() - full.right();
    ui.advance_cursor_after_rect(full);
}

fn details(ui: &mut Ui, app: &mut App) {
    // Dense: rows close together, controls 20 to 24 px tall, text a size smaller.
    let spacing = ui.spacing_mut();
    spacing.item_spacing.y = 2.0;
    spacing.interact_size.y = 20.0;
    spacing.button_padding.y = 1.0;
    spacing.indent = 12.0;
    let styles = &mut ui.style_mut().text_styles;
    styles.insert(egui::TextStyle::Body, carbon::sans(VALUE));
    styles.insert(egui::TextStyle::Button, carbon::sans(VALUE));
    // A row of the inverted tree is selected in the list alone.
    let picked = app.tree.picked.clone().filter(|_| app.selection == Selection::None);
    if let Some(picked) = picked {
        return together(ui, app, &picked);
    }
    match app.selection {
        Selection::None => {
            title(ui, app, &tr!("info-nothing").into());
            ui.label(RichText::new(tr!("info-nothing.hint")).color(carbon::of(ui).text_secondary));
        }
        Selection::Series(key) => series(ui, app, key),
        Selection::File(id) => file(ui, app, id),
        Selection::Group(id, g) => group(ui, app, id, g),
    }
}

/// What is under the first line, filling the rest of the panel and scrolling when it does not fit.
fn below_heading(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    add: impl FnOnce(&mut Ui),
) {
    egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, add);
}

/// A section's title, semibold.
fn section_title(ui: &mut Ui, title: &str) -> egui::Response {
    ui.label(RichText::new(title).font(carbon::semibold(VALUE)))
}

/// A section's header: a line, and its title under it. The line is drawn in the space above the
/// title, which takes no more room than that.
fn section_header(ui: &mut Ui, title: &str) -> egui::Response {
    let top = ui.cursor().min.y;
    ui.add_space(6.0);
    let header = section_title(ui, title);
    let line = egui::Stroke::new(1.0, carbon::of(ui).border_subtle_00);
    ui.painter().hline(ui.max_rect().x_range(), top + 2.5, line);
    header
}

/// Set for a frame by the link to the Issues, which can be out of sight below.
fn jump_to_issues() -> egui::Id {
    egui::Id::unique("inspector: jump to the issues")
}

/// The width of the keys' column: the keys of every section line up.
const KEY_W: f32 = 88.0;
/// Between a key and what goes with it.
const KEY_GAP: f32 = 12.0;
/// How far a key beside a field is lowered, to its middle.
const FIELD: f32 = 4.0;

/// A row of the panel's tables: a key in its column, at the top, and what goes with it --
/// unlike a grid's, which are centred on the row, the keys of values that take several
/// lines stay by their first. `drop` lowers the key: by [`FIELD`] beside a field.
fn cells<R>(
    ui: &mut Ui,
    key: impl Into<WidgetText>,
    drop: f32,
    value: impl FnOnce(&mut Ui) -> R,
) -> (egui::Response, R) {
    let top_down = egui::Layout::top_down(egui::Align::Min);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = KEY_GAP;
        let key = ui
            .allocate_ui_with_layout(egui::vec2(KEY_W, 0.0), top_down, |ui| {
                ui.set_width(KEY_W);
                ui.add_space(drop);
                ui.add(egui::Label::new(key).wrap())
            })
            .inner;
        let width = ui.available_width();
        let value = ui
            .allocate_ui_with_layout(egui::vec2(width, 0.0), top_down, |ui| {
                ui.set_width(width);
                value(ui)
            })
            .inner;
        (key, value)
    })
    .inner
}

/// A key, in Carbon's `label-01`, and its value.
fn row(ui: &mut Ui, key: &str, value: impl Into<WidgetText>) {
    let key = carbon::key(ui, key);
    cells(ui, key, 1.0, |ui| ui.add(egui::Label::new(value).wrap()));
}

/// A key and a name, its alias in italics.
fn name_row(ui: &mut Ui, key: &str, name: &Name) {
    row(ui, key, named(name));
}

/// A name as the panel sets its values.
fn named(name: &Name) -> egui::text::LayoutJob {
    name.job(&carbon::sans(VALUE), egui::Color32::PLACEHOLDER)
}

/// The field for the alias of a file or a series: what is typed in it is there at once.
fn alias_row(ui: &mut Ui, app: &mut App, of: Named) {
    let mut alias = app.aliases.typed(of).to_owned();
    let size = egui::vec2((ui.available_width() - KEY_W - KEY_GAP).max(48.0), 24.0);
    let key = carbon::key(ui, tr!("common-alias"));
    let (_, field) = cells(ui, key, FIELD, |ui| {
        carbon::name_field(ui, &mut alias, ("alias of", of), tr!("tree-alias-none"), size, |a| {
            Name::alias(a)
        })
    });
    app.inspector.alias = Some(field.rect);
    if field.changed() {
        app.act(Action::SetAlias(of, alias));
    }
}

/// A key and a value that is a number, or mostly numbers: they in Plex Mono.
fn nrow(ui: &mut Ui, key: &str, value: &str) {
    let job = carbon::numbers_in(value, VALUE, carbon::of(ui).text_primary);
    row(ui, key, job);
}

/// Rows of keys and values, one under the other.
fn table(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.vertical(add);
}

/// A number to set, as Carbon's number input, small: a field with a line under it.
fn number(ui: &mut Ui, value: egui::DragValue<'_>) -> egui::Response {
    let size = egui::vec2(ui.available_width().clamp(48.0, 180.0), 24.0);
    carbon::number_field(ui, size, value)
}

/// A number to set, and beside it the button that sets it back, which is there for one that
/// was `changed`. The button.
fn resettable(
    ui: &mut Ui,
    value: egui::DragValue<'_>,
    changed: bool,
    hint: &str,
) -> egui::Response {
    const BUTTON: f32 = 24.0;
    const GAP: f32 = 4.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let width = (ui.available_width() - GAP - BUTTON).max(48.0);
        ui.allocate_ui(egui::vec2(width.min(180.0), BUTTON), |ui| number(ui, value));
        ui.add_enabled_ui(changed, |ui| carbon::icon_button(ui, Icon::Reset, BUTTON))
            .inner
            .hint(hint)
    })
    .inner
}

/// A Carbon dropdown for a value out of `values`, `width` wide.
fn dropdown<V: PartialEq + Clone>(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    current: &mut V,
    selected: String,
    values: impl IntoIterator<Item = (V, String)>,
    width: f32,
) {
    carbon::Dropdown::new(id, selected).width(width).font(VALUE).show(ui, |ui| {
        for (v, text) in values {
            carbon::option(ui, current, v, text);
        }
    });
}

// --- a series ----------------------------------------------------------------------------

fn series(ui: &mut Ui, app: &mut App, key: SeriesKey) {
    let Some(ds) = app.dataset(key.file).cloned() else { return };
    let Some(s) = ds.series(key.series) else { return };
    let name = app.series_name(key);
    let title = title(ui, app, &name);
    if app.kind_of(key) == ScriptKind::Highlight {
        return highlights(ui, app, &ds, key, s);
    }
    if s.dtype.is_plottable() {
        // A right click on the name, as on its plot: its Plot Settings.
        let title = title.interact(egui::Sense::click());
        let mut acts = Vec::new();
        carbon::context_menu(&title).show(|ui| {
            crate::plot_header::plot_options(ui, app, key, &mut acts, &mut Vec::new());
        });
        for act in acts {
            app.act(act);
        }
    }

    // Transform Data as tall as it is, unless that leaves the Information less than its
    // least: then it scrolls too. Each header stays above what scrolls under it. This one has
    // the line of the name above it, and needs none of its own.
    let kpis = app.result(key.file).is_some_and(|d| d.kind == ScriptKind::Kpi);
    let top = ui.cursor().min.y;
    section_title(ui, if kpis { tr!("chrome-tab-kpis") } else { tr!("info-transform") });
    let header_h = ui.cursor().min.y - top + 6.0;
    // Below it: a gap, the Information's header (a line taller than this one) and its least.
    let gap = ui.spacing().item_spacing.y + 4.0;
    let room = ui.available_height() - gap - header_h - INFO_LEAST;
    let top = ui.cursor().min.y;
    let shown = egui::ScrollArea::vertical()
        .id_salt(("transform", key))
        .max_height(room.max(40.0))
        .min_scrolled_height(40.0)
        .auto_shrink([false, true])
        .show(ui, |ui| match kpis {
            true => kpi_values(ui, app, key.file),
            false => transform(ui, app, key),
        });
    // Its inner rectangle is what it may take; it shrinks to what it holds.
    let bottom = ui.cursor().min.y - ui.spacing().item_spacing.y;
    let taken = egui::Rect::from_x_y_ranges(shown.inner_rect.x_range(), top..=bottom);
    app.inspector.transform = Some((taken, shown.content_size.y));
    ui.add_space(4.0);
    section_header(ui, tr!("info-information"));
    scrolled(ui, app, key, |ui, app| {
        information(ui, app, &ds, key, s);
        ui.add_space(4.0);
        issues(ui, app, &ds, key, s);
    });
}

/// What is under the header of the Information: it takes the rest of the panel, and scrolls.
fn scrolled(ui: &mut Ui, app: &mut App, key: SeriesKey, add: impl FnOnce(&mut Ui, &mut App)) {
    let scroll = egui::ScrollArea::vertical().id_salt(("information", key)).auto_shrink(false);
    let shown = scroll.show(ui, |ui| add(ui, app));
    app.inspector.information = Some((shown.inner_rect, shown.content_size.y));
}

/// What a highlight script found: where, and what each says. They are at the values of what they
/// were found in, and have none of their own: no unit, nothing to transform, and no samples.
fn highlights(ui: &mut Ui, app: &mut App, ds: &Dataset, key: SeriesKey, s: &SeriesInfo) {
    let Some(d) = app.result(key.file) else { return };
    let (source, waits, failed) = (d.source, d.keeps_waiting(), d.failure.is_some());
    let listed = app.highlights_listed(key.file);
    // The first section has the line of the name above it.
    section_title(ui, tr!("info-information"));
    scrolled(ui, app, key, |ui, app| {
        table(ui, |ui| {
            row(ui, tr!("info-name"), s.name.as_str());
            alias_row(ui, app, Named::Series(key));
            name_row(ui, tr!("info-file"), &app.file_name(app.root(key.file)));
            made_from(ui, app, source);
            match &listed {
                Some(all) => nrow(ui, tr!("info-found"), &all.len().to_string()),
                None if waits => row(ui, tr!("info-state"), tr!("info-state-running")),
                None if failed => row(ui, tr!("info-state"), tr!("info-kpis-failed")),
                None => {}
            }
        });
        ui.add_space(2.0);
        if let Some(all) = listed.filter(|all| all.len() > 0) {
            let title = tr!("info-highlights", n = all.len());
            let accordion = carbon::accordion(title).shared("highlights");
            let (row, body) = accordion.show(ui, |ui| highlight_list(ui, key, &all));
            app.inspector.highlights = Some((row.rect, body));
        }
        made_by(ui, app, key.file);
        ui.add_space(4.0);
        issues(ui, app, ds, key, s);
    });
}

/// How tall the list of highlights is before it scrolls.
const HIGHLIGHTS_H: f32 = 288.0;

/// All of them, each with where it is, and under that what it says. Those that are drawn.
fn highlight_list(ui: &mut Ui, key: SeriesKey, all: &Listed) -> egui::Rect {
    const DOT: f32 = 8.0;
    const LINE: f32 = 18.0;
    let t = carbon::of(ui);
    // Of one height, or a long list could not be scrolled without all of it being laid out.
    let tall = if all.is_labelled() { 2.0 * LINE + 6.0 } else { LINE + 4.0 };
    ui.spacing_mut().item_spacing.y = 0.0;
    let area = egui::ScrollArea::vertical().id_salt(("highlights", key)).max_height(HIGHLIGHTS_H);
    let shown = area.auto_shrink([false, true]).show_rows(ui, tall, all.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for line in range.filter_map(|n| all.line(n, t.dark)) {
            let size = egui::vec2(ui.available_width(), tall);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
            let middle = egui::pos2(rect.left() + DOT / 2.0, rect.top() + LINE / 2.0 + 1.0);
            ui.painter().circle_filled(middle, DOT / 2.0, line.ink);
            let room = rect.with_min_x(rect.left() + DOT + 8.0);
            let mut write = |top: f32, x: egui::Rangef, align, text: egui::text::LayoutJob| {
                let line = egui::Rect::from_x_y_ranges(x, top..=top + LINE);
                let layout = egui::Layout::left_to_right(egui::Align::Center)
                    .with_main_align(align)
                    .with_main_justify(true);
                let mut at = ui.new_child(egui::UiBuilder::new().max_rect(line).layout(layout));
                at.add(egui::Label::new(text).selectable(false).truncate().halign(align)).rect
            };
            let said = |text: &str, colour| carbon::numbers_in(text, VALUE, colour);
            let half = room.left() + room.width() * 0.55;
            let (start, end) = (egui::Align::Min, egui::Align::Max);
            let (at, value) = match line.at.is_empty() {
                true => (&line.value, &line.at),
                false => (&line.at, &line.value),
            };
            let wide = if value.is_empty() { room.right() } else { half - 8.0 };
            let first = rect.top() + 1.0;
            write(first, egui::Rangef::new(room.left(), wide), start, said(at, t.text_primary));
            if !value.is_empty() {
                let x = egui::Rangef::new(half, room.right());
                write(first, x, end, said(value, t.text_primary));
            }
            let says = [&*line.label, &*line.note].map(str::trim);
            let says = says.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>();
            if !says.is_empty() {
                let text = says.join(" · ").replace('\n', " ");
                let font = carbon::sans(VALUE);
                let text = egui::text::LayoutJob::simple_singleline(text, font, t.text_secondary);
                write(first + LINE, room.x_range(), start, text);
                let whole = [&[at.as_str(), value.as_str()], &says[..]].concat();
                let whole: Vec<&str> = whole.into_iter().filter(|text| !text.is_empty()).collect();
                response.hint(whole.join("\n"));
            }
        }
    });
    shown.inner_rect
}

/// The values a KPI script returned, in the units they are shown in.
fn kpi_values(ui: &mut Ui, app: &App, id: FileId) {
    let Some(d) = app.result(id) else { return };
    let Some(kpis) = d.kpis().filter(|kpis| !kpis.is_empty()) else {
        let says = match (&d.failure, d.keeps_waiting()) {
            (Some(_), _) => tr!("info-kpis-failed"),
            (_, true) => tr!("info-kpis-waiting"),
            _ => tr!("info-kpis-none"),
        };
        ui.label(RichText::new(says).color(carbon::of(ui).text_helper));
        return;
    };
    table(ui, |ui| {
        for kpi in kpis.iter() {
            let (unit, by) = app.unit_shown(&kpi.unit);
            match kpi.value {
                None => row(
                    ui,
                    &kpi.name,
                    RichText::new(tr!("kpi-empty-value")).color(carbon::of(ui).text_helper),
                ),
                Some(v) if unit.label().is_empty() => nrow(ui, &kpi.name, &text::number(v * by)),
                Some(v) => {
                    let unit = crate::units::shown(unit.label());
                    nrow(ui, &kpi.name, &format!("{} {unit}", text::number(v * by)));
                }
            }
        }
    });
}

/// What is wrong with a series, or missing, and how it is set right. Nothing, if nothing is.
fn issues(ui: &mut Ui, app: &mut App, ds: &Dataset, key: SeriesKey, s: &SeriesInfo) {
    let failure = app.result(key.file).and_then(|d| d.failure.clone());
    // What has no values of its own is at the times and the places of what it was found in.
    let own = app.has_values(key);
    let time = ds.time_base(s.time_base).filter(|_| own);
    let unclear = time.filter(|t| t.confidence.needs_attention());
    let no_unit = lacks_unit(app, key, s);
    let no_place = own && app.unplaced(key).is_some();
    if failure.is_none() && unclear.is_none() && !no_unit && !no_place {
        return;
    }
    // The line over it is that of the last row above.
    ui.add_space(4.0);
    let header = section_title(ui, tr!("info-issues"));
    if let Some(failure) = &failure {
        script_issue(ui, app, key.file, failure);
        ui.add_space(8.0);
    }
    if let Some(tb) = unclear {
        time_issue(ui, app, ds, key, tb);
        ui.add_space(8.0);
    }
    if no_place {
        position_issue(ui, app, key);
        ui.add_space(8.0);
    }
    if no_unit {
        unit_issue(ui, app, key);
    }
    ui.add_space(8.0);
    if ui.ctx().data_mut(|d| d.remove_temp::<bool>(jump_to_issues())).unwrap_or(false) {
        header.scroll_to_me(Some(egui::Align::Min));
    }
}

/// Whether a series is of numbers and nobody says what of: neither its file, in a unit that can
/// be read, nor the user. What a script has not made yet has nothing a unit could be missing
/// from.
fn lacks_unit(app: &App, key: SeriesKey, s: &SeriesInfo) -> bool {
    if !app.has_values(key) {
        return false;
    }
    let there = app.handle_of(key.file).is_some() || app.result(key.file).is_none();
    let assigned = app.unit_overrides.contains_key(&key);
    there && s.dtype.is_plottable() && !assigned && units::says_nothing(&app.unit_of(key))
}

/// A link to the Issues, which can be out of sight below.
fn issues_link(ui: &mut Ui, text: &str) {
    if ui.link(text).hint(tr!("info-issues.hint")).clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(jump_to_issues(), true));
    }
}

/// The unit of a series that has none: the quantity, then a unit of it.
fn unit_issue(ui: &mut Ui, app: &mut App, key: SeriesKey) {
    // No fault of the series, and nothing is drawn wrong for it: it is not marked in the tree.
    let given = app.unit_of(key).raw.clone();
    let title = given.map_or_else(
        || tr!("info-unit-none").to_owned(),
        |raw| tr!("info-unit-unknown", unit = raw),
    );
    carbon::notification(ui, Severity::Info, |ui| {
        ui.label(RichText::new(title).font(carbon::semibold(VALUE)));
        ui.label(tr!("info-unit-assign"));
    });
    ui.add_space(4.0);
    if app.assign.as_ref().is_none_or(|(k, _)| *k != key) {
        app.assign = Some((key, units::AssignDraft::new()));
    }
    let Some((_, draft)) = app.assign.as_mut() else { return };
    let mut assign = None;
    let mut button = egui::Rect::NOTHING;
    let quantity = ui.scope(|ui| {
        let quantity = units::assign_ui(ui, draft);
        // A unit that can be read: one that cannot would leave the series as unknown as it
        // was, under another name.
        let unit = units::unit_for(&draft.pick);
        let ready = draft.measure.is_some() && !unit.is_none();
        let go = ui.add_enabled(ready, Button::primary(tr!("info-assign")).size(Size::Xs));
        button = go.rect;
        if go.clicked() {
            assign = Some(unit);
        }
        quantity.rect
    });
    app.inspector.assign = Some((quantity.inner, button));
    if let Some(unit) = assign {
        app.act(Action::SetUnit(key, Some(unit)));
    }
}

/// Why a script made nothing: the error, where in the script it was raised, and another try.
fn script_issue(ui: &mut Ui, app: &mut App, id: FileId, failure: &Failure) {
    carbon::notification(ui, Severity::Error, |ui| {
        ui.label(RichText::new(tr!("info-made-nothing")).font(carbon::semibold(VALUE)));
        ui.add(egui::Label::new(&failure.text).wrap());
    });
    if !failure.detail.is_empty() {
        ui.add_space(4.0);
        let detail = RichText::new(&failure.detail).font(carbon::mono(carbon::LABEL));
        ui.add(egui::Label::new(detail).wrap());
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.add(Button::primary(tr!("info-run-again")).size(Size::Xs)).clicked() {
            app.act(Action::RunResult(id));
        }
        let reload = ui.add(Button::ghost(tr!("info-reload")).size(Size::Xs));
        if reload.hint(tr!("info-reload.hint")).clicked() {
            app.act(Action::ReloadScripts);
        }
    });
}

/// The time of a series the file leaves unclear: what is known, and the editor that sets it.
/// Once it is set, the issue is gone, and so is this.
fn time_issue(ui: &mut Ui, app: &mut App, ds: &Dataset, key: SeriesKey, tb: &TimeBase) {
    if app.result(key.file).is_some() {
        // It is its source's time, and set there.
        let Some(root) = app.root_series(key) else { return };
        carbon::notification(ui, Severity::Warning, |ui| {
            ui.label(RichText::new(tr!("info-time-unclear")).font(carbon::semibold(VALUE)));
            ui.label(tr!("info-time-unclear-source"));
        });
        ui.add_space(4.0);
        let go = ui.add(Button::primary(tr!("info-go-there")).size(Size::Xs));
        if go.hint(tr!("info-go-there.hint")).clicked() {
            app.act(Action::Select(Selection::Series(root)));
        }
        return;
    }
    carbon::notification(ui, Severity::Warning, |ui| {
        ui.label(RichText::new(tr!("info-time-unclear")).font(carbon::semibold(VALUE)));
        ui.label(tr!(
            "info-time-unclear-because",
            why = text::quoted(tb.note.as_deref().unwrap_or(confidence(tb.confidence)))
        ));
    });
    ui.add_space(4.0);
    time_editor(ui, app, ds, key, tb);
}

/// Nobody said where a series was recorded, or what was said will not do: what the dialog on the
/// map says, and the same fields. What a script made was recorded where what it was made from was.
fn position_issue(ui: &mut Ui, app: &mut App, key: SeriesKey) {
    let Some((file, time)) = app.time_of(key) else { return };
    let failure = dialog::failure(app, key);
    dialog::notice(ui, failure.as_deref(), &tr!("info-not-on-map").into());
    ui.add_space(4.0);
    app.geo.last.panel = dialog::editor(ui, app, "issues", file, time);
}

/// Where a series was recorded: which channels say so, to be set, changed and taken away.
fn position(ui: &mut Ui, app: &mut App, key: SeriesKey) {
    let Some((file, time)) = app.time_of(key) else { return };
    let unplaced = app.unplaced(key).is_some();
    let path = app.path_of(key);
    let (row, body) = carbon::accordion(tr!("info-position")).shared("position").show(ui, |ui| {
        if unplaced {
            issues_link(ui, tr!("info-position-missing"));
            return;
        }
        if let Some(path) = &path {
            let names =
                [&path.channels.x, &path.channels.y].map(|ids| app.channel_names(file, ids));
            let [x, y] = path.channels.kind.axes();
            table(ui, |ui| {
                name_row(ui, y, &names[1]);
                name_row(ui, x, &names[0]);
                // It is known once the map is shown.
                let Some(track) = app.geo.track(path) else { return };
                nrow(ui, tr!("info-length"), &distance(track.length(), app.geo.in_metres(path)));
                nrow(ui, tr!("info-positions"), &track.len().to_string());
                if track.gaps() > 0 {
                    nrow(ui, tr!("info-gaps"), &track.gaps().to_string());
                }
            });
            ui.add_space(4.0);
        }
        app.geo.last.panel = dialog::editor(ui, app, "position", file, time);
    });
    app.inspector.position = Some((row.rect, body.is_some()));
}

fn transform(ui: &mut Ui, app: &mut App, key: SeriesKey) {
    let mut t = app.transform(key);
    let before = t;
    // The offset is added before the unit conversion, so it is in the series' own unit —
    // the one assigned to it, if the file did not give one.
    let src = app.unit_of(key).into_owned();
    let unit = units::shown(src.label());
    let mut conv = app.conversion_of(key);
    let conv_before = conv.clone();
    let measure = app.measure(key);
    // Values in no unit are in none to convert from, and some units are the only one there is.
    let can = match units::converts(&src) {
        units::Converts::NeedsUnit if app.unit_overrides.contains_key(&key) => {
            units::Converts::NoOther
        }
        can => can,
    };
    let converts = can == units::Converts::Yes;
    let mut resets = [None; 3];
    let mut convert = None;
    table(ui, |ui| {
        let usual = Transform::default();
        let shift = carbon::number(&mut t.shift).speed(0.01).suffix(" s").max_decimals(9);
        let changed = before.shift != usual.shift;
        let (shift_key, reset) = cells(ui, carbon::key(ui, tr!("info-shift")), FIELD, |ui| {
            resettable(ui, shift, changed, tr!("info-shift-reset"))
        });
        shift_key.hint(tr!("info-shift.hint"));
        resets[0] = Some((reset.rect, changed));
        if reset.clicked() {
            t.shift = usual.shift;
        }
        let suffix = if unit.is_empty() { String::new() } else { format!(" {unit}") };
        let offset = carbon::number(&mut t.offset).speed(0.01).suffix(suffix).max_decimals(9);
        let changed = before.offset != usual.offset;
        let (offset_key, reset) = cells(ui, carbon::key(ui, tr!("info-offset")), FIELD, |ui| {
            resettable(ui, offset, changed, tr!("info-offset-reset"))
        });
        offset_key.hint(tr!("info-offset.hint"));
        resets[1] = Some((reset.rect, changed));
        if reset.clicked() {
            t.offset = usual.offset;
        }
        let scale = carbon::number(&mut t.scale).speed(0.001).max_decimals(9);
        let changed = before.scale != usual.scale;
        let (scale_key, reset) = cells(ui, carbon::key(ui, tr!("info-scale")), FIELD, |ui| {
            resettable(ui, scale, changed, tr!("info-scale-reset"))
        });
        scale_key.hint(tr!("info-scale.hint"));
        resets[2] = Some((reset.rect, changed));
        if reset.clicked() {
            t.scale = usual.scale;
        }
        // "[] Convert to < >", under Scale and lined up with the fields.
        // Units that have no room beside it get a line, from its start if they need that.
        let room = ui.available_width() - KEY_W - KEY_GAP;
        let mut beside = true;
        ui.horizontal(|ui| {
            ui.add_space(KEY_W + KEY_GAP);
            if !converts {
                let mut off = false;
                let tick = carbon::Checkbox::new(&mut off, tr!("info-convert"));
                let why = if can == units::Converts::NeedsUnit {
                    tr!("info-convert-no-unit").to_owned()
                } else {
                    tr!("info-convert-no-other", unit = unit)
                };
                let tick = ui.add_enabled(false, tick).hint_disabled(why);
                convert = Some((tick.rect, false));
                return;
            }
            let tick = carbon::checkbox(ui, &mut conv.enabled, tr!("info-convert"))
                .hint(tr!("info-convert.hint"));
            convert = Some((tick.rect, true));
            beside = ui.available_width() >= units::convert_width(measure);
            if beside {
                units::convert_to(ui, measure, &src, &mut conv);
            }
        });
        if !beside {
            ui.horizontal(|ui| {
                if units::convert_width(measure) <= room {
                    ui.add_space(KEY_W + KEY_GAP);
                }
                units::convert_to(ui, measure, &src, &mut conv);
            });
        }
    });
    (app.inspector.resets, app.inspector.convert) = (resets, convert);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let reset = Button::ghost(tr!("info-reset-all")).size(Size::Xs);
        let converted = conv.enabled && converts;
        if ui.add_enabled(!t.is_identity() || converted, reset).clicked() {
            t = Transform::default();
            conv.enabled = false;
        }
        // All its lines are beside the button.
        ui.vertical(|ui| {
            ui.add_space(4.0);
            carbon::helper(ui, tr!("info-order"));
        });
    });
    if !t.shift.is_finite() || !t.offset.is_finite() || !t.scale.is_finite() {
        t = before;
    }
    if t != before {
        app.act(Action::SetTransform(key, t));
    }
    if conv != conv_before {
        app.act(Action::SetConvert(key, conv));
    }
}

pub(crate) fn group_path(ds: &Dataset, g: Option<GroupId>) -> String {
    groups_to(ds, g).join(" › ")
}

fn ucum_text(status: UcumStatus) -> &'static str {
    match status {
        UcumStatus::None => tr!("info-ucum-none"),
        UcumStatus::Exact => tr!("info-ucum-exact"),
        UcumStatus::Mapped => tr!("info-ucum-mapped"),
        UcumStatus::Annotated => tr!("info-ucum-annotated"),
        UcumStatus::Unknown => tr!("info-ucum-unknown"),
    }
}

/// The Unit and UCUM rows of a series. One the file left without a unit gets it in the Issues,
/// and it can be taken away again here.
fn unit_rows(ui: &mut Ui, app: &mut App, key: SeriesKey, s: &SeriesInfo) {
    let assigned = app.unit_overrides.contains_key(&key);
    let unit = app.unit_of(key).into_owned();
    if lacks_unit(app, key, s) {
        let given =
            unit.raw.as_deref().map_or_else(|| tr!("info-unit-missing").to_owned(), units::shown);
        let text = tr!("info-unit-see", given = given);
        cells(ui, carbon::key(ui, tr!("info-unit")), 1.0, |ui| issues_link(ui, &text));
    } else {
        row(ui, tr!("info-unit"), unit.raw.as_deref().map_or_else(|| "—".into(), units::shown));
    }
    if unit.status != UcumStatus::None {
        let note = match unit.status {
            _ if assigned => tr!("info-ucum-assigned"),
            UcumStatus::Mapped if app.result(key.file).is_some() => tr!("info-ucum-spelling"),
            status => ucum_text(status),
        };
        row(ui, "UCUM", format!("{} ({})", unit.ucum.as_deref().unwrap_or("—"), note));
    }
    if assigned && ui.add(Button::ghost(tr!("info-unit-remove")).size(Size::Xs)).clicked() {
        app.act(Action::SetUnit(key, None));
    }
}

/// How tall the source of a script is in the panel before it scrolls.
const SOURCE_H: f32 = 240.0;

/// What made a result: the script, its settings, what it was made from, and the script itself.
fn made_by(ui: &mut Ui, app: &mut App, id: FileId) {
    if app.result(id).is_none() {
        return;
    }
    let accordion = carbon::accordion(tr!("chrome-post")).shared("made by");
    let (row, body) = accordion.show(ui, |ui| table(ui, |ui| made_by_rows(ui, app, id)));
    app.inspector.folds[0] = Some((row.rect, body.is_some()));
}

/// The row for what a result was made from, which leads there.
fn made_from(ui: &mut Ui, app: &mut App, source: MadeOf) {
    let from = named(&app.source_name(source));
    let key = carbon::key(ui, tr!("info-made-from"));
    let (hint, there) = match source {
        MadeOf::Series(key) => (tr!("info-made-from-series"), Selection::Series(key)),
        MadeOf::Group(file, group) => (tr!("info-made-from-group"), Selection::Group(file, group)),
        MadeOf::File(file) => (tr!("info-made-from-file"), Selection::File(file)),
    };
    if cells(ui, key, 1.0, |ui| ui.link(from)).1.hint(hint).clicked() {
        app.act(Action::Select(there));
    }
}

fn made_by_rows(ui: &mut Ui, app: &mut App, id: FileId) {
    let Some(d) = app.result(id) else { return };
    let (script, source, waits) = (d.name.clone(), d.source, d.keeps_waiting());
    let description = app.post.script(&d.script).map(|s| s.description.clone());
    let declared = app.post.script(&d.script).map(|s| &s.settings[..]).unwrap_or_default();
    let settings: Vec<(String, String)> = declared
        .iter()
        .map(|s| (s.title.to_string(), s.shown(d.settings.get(&s.name).unwrap_or(&s.default))))
        .collect();
    let file = app.script_file(&d.script);
    row(ui, tr!("info-script"), script.as_str());
    if let Some(mark) = app.ai_mark(id) {
        let mut acts = Vec::new();
        cells(ui, carbon::key(ui, tr!("info-written-by")), 1.0, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                carbon::ai_label(ui, carbon::AI_MINI, |ui| {
                    crate::ai::label::about(ui, app, id, &mut acts);
                });
                let by = match (&mark.through, mark.by.as_str()) {
                    (Some(_), _) => tr!("info-written-through").to_owned(),
                    (None, "") => tr!("info-written-ai").to_owned(),
                    (None, by) => by.to_owned(),
                };
                ui.add(egui::Label::new(by).wrap());
            });
        });
        acts.into_iter().for_each(|act| app.act(act));
    }
    if let Some(text) = description.filter(|d| !d.is_empty()) {
        row(ui, tr!("info-description"), text.as_str());
    }
    made_from(ui, app, source);
    for (name, value) in settings {
        nrow(ui, &name, &value);
    }
    if waits {
        row(ui, tr!("info-state"), tr!("info-state-running"));
    }
    row(ui, tr!("info-file"), file.display().to_string());
    ui.add_space(4.0);
    app.post.read_source(&file);
    let by_ai = app.ai_mark(id).is_some_and(|mark| mark.through.is_none());
    let shown = app.post.source.show_of(ui, "made by source", SOURCE_H, true, by_ai.then_some(0));
    app.inspector.source = Some(shown.rect);
}

fn information(ui: &mut Ui, app: &mut App, ds: &Dataset, key: SeriesKey, s: &SeriesInfo) {
    let handle = app.handle_of(key.file);
    let stats = handle.as_ref().and_then(|h| h.stats(key.series));
    // There is nothing to say of the samples and the time of a result there is not.
    let result = app.result(key.file);
    let missing = result.is_some_and(|d| handle.is_none() || !d.kind.has_values());
    table(ui, |ui| {
        row(ui, tr!("info-name"), s.name.as_str());
        alias_row(ui, app, Named::Series(key));
        name_row(ui, tr!("info-file"), &app.file_name(app.root(key.file)));
        if missing {
            return;
        }
        let path = group_path(ds, s.group);
        if !path.is_empty() {
            row(ui, tr!("info-group"), path);
        }
        unit_rows(ui, app, key, s);
        row(ui, tr!("info-type"), s.dtype.name());
        nrow(ui, tr!("info-samples"), &s.len.to_string());
        if let Some(st) = stats {
            nrow(ui, tr!("info-minimum"), &text::number(st.min));
            nrow(ui, tr!("info-maximum"), &text::number(st.max));
            nrow(ui, tr!("info-mean"), &text::number(st.mean));
            if st.valid != st.count {
                nrow(
                    ui,
                    tr!("info-valid"),
                    &tr!("info-valid-of", valid = st.valid, count = st.count),
                );
            }
        } else if s.dtype.is_plottable() {
            row(
                ui,
                tr!("info-statistics"),
                RichText::new(tr!("info-statistics-later")).color(carbon::of(ui).text_helper),
            );
        }
        if s.has_invalidation {
            row(ui, tr!("info-invalid"), tr!("info-invalid-gaps"));
        }
        if let Some(c) = &s.conversion {
            nrow(ui, tr!("info-conversion"), c.as_str());
        }
        if let Some(c) = &s.comment {
            row(ui, tr!("info-comment"), c.as_str());
        }
        if s.is_master {
            row(ui, tr!("info-role"), tr!("info-role-master"));
        }
        if let Some(p) = s.parent.and_then(|p| ds.series(p)) {
            name_row(
                ui,
                tr!("info-part-of"),
                &app.series_name(SeriesKey { file: key.file, series: p.id }),
            );
        }
        if !s.children.is_empty() {
            let parts = s.children.iter().filter_map(|c| ds.series(*c)).map(|c| c.id);
            let names = parts.map(|series| app.series_name(SeriesKey { file: key.file, series }));
            name_row(ui, tr!("info-parts"), &Name::joined(&names.collect::<Vec<_>>(), ", "));
        }
    });
    ui.add_space(2.0);
    made_by(ui, app, key.file);
    if missing {
        return;
    }
    if !s.dtype.is_plottable() {
        if let Some(h) = &handle {
            preview(ui, h, key, s);
        }
    }

    if let Some(tb) = ds.time_base(s.time_base) {
        time_base(ui, app, ds, key, s, tb);
        position(ui, app, key);
    }
    if let Some(values) = &s.value_table {
        carbon::accordion(tr!("info-value-table", n = values.entries.len()))
            .id_salt(("values", key))
            .show(ui, |ui| {
                table(ui, |ui| {
                    for (lo, hi, t) in values.entries.iter().take(500) {
                        let k = if lo == hi {
                            text::number(*lo)
                        } else {
                            format!("{} … {}", text::number(*lo), text::number(*hi))
                        };
                        cells(ui, carbon::num(k), 0.0, |ui| {
                            ui.add(egui::Label::new(t.as_str()).wrap())
                        });
                    }
                    if let Some(d) = &values.default {
                        row(ui, tr!("info-value-otherwise"), d.as_str());
                    }
                });
            });
    }
    metadata_of(ui, app, key.file, Item::Series(key.series), &s.metadata);
}

/// The metadata of a group or a series: what was read of it when its file was opened, and what
/// is read now that it is selected.
fn metadata_of(ui: &mut Ui, app: &mut App, file: FileId, of: Item, known: &Metadata) {
    let asked = app.attributes_of(file, of).map(|a| a.found.as_ref());
    let (more, reading, failure) = match asked {
        None => (None, false, None),
        Some(None) => (None, true, None),
        Some(Some(Ok(m))) => (Some(m), false, None),
        Some(Some(Err(e))) => (None, false, Some(e)),
    };
    let n = known.len() + more.map_or(0, Metadata::len);
    if n == 0 && asked.is_none() {
        return;
    }
    let title =
        if reading { tr!("info-metadata").to_owned() } else { tr!("info-metadata-of", n = n) };
    let (row, body) = carbon::accordion(title).shared("metadata").show(ui, |ui| {
        metadata(ui, known.iter().chain(more.into_iter().flatten()));
        if reading {
            ui.horizontal(|ui| {
                ui.add(carbon::spinner(ui, 16.0));
                carbon::helper(ui, tr!("info-reading"));
            });
        }
        if let Some(e) = failure {
            ui.colored_label(carbon::of(ui).text_error, e);
        }
    });
    app.inspector.folds[2] = Some((row.rect, body.is_some()));
}

/// The first samples of a series that cannot be drawn (text, bytes).
fn preview(ui: &mut Ui, handle: &tsmodel::DatasetHandle, key: SeriesKey, s: &SeriesInfo) {
    let n = s.len.min(20);
    if n == 0 {
        return;
    }
    carbon::accordion(tr!("info-first-samples")).id_salt(("preview", key)).show(ui, |ui| {
        // Read once, not every frame: a range of a compressed column is a page decoded.
        let id = egui::Id::unique(("preview samples", key));
        let read = ui.data(|d| d.get_temp::<Arc<tsmodel::Result<Values>>>(id));
        let read = read.unwrap_or_else(|| {
            let read = Arc::new(handle.series_range(key.series, 0..n));
            ui.data_mut(|d| d.insert_temp(id, read.clone()));
            read
        });
        match read.as_ref() {
            Ok(v) => table(ui, |ui| {
                // What a path into a compound can be made of.
                if let Data::Record(records) = &v.data {
                    row(ui, tr!("info-fields"), carbon::num(records.layout().to_string()));
                }
                for i in 0..v.len() {
                    let mut t = v.format(i);
                    if t.len() > 200 {
                        let cut = (0..=200).rev().find(|&c| t.is_char_boundary(c)).unwrap_or(0);
                        t.truncate(cut);
                        t.push('…');
                    }
                    let index = carbon::num(i.to_string()).color(carbon::of(ui).text_secondary);
                    cells(ui, index, 0.0, |ui| ui.add(egui::Label::new(carbon::num(t)).wrap()));
                }
            }),
            Err(e) => {
                ui.colored_label(carbon::of(ui).text_error, e.to_string());
            }
        }
    });
}

fn quantity(q: Quantity) -> &'static str {
    match q {
        Quantity::Time => tr!("info-quantity-time"),
        Quantity::Angle => tr!("info-quantity-angle"),
        Quantity::Distance => tr!("info-quantity-distance"),
        Quantity::Index => tr!("info-quantity-index"),
        Quantity::Other => tr!("info-quantity-other"),
    }
}

fn confidence(c: Confidence) -> &'static str {
    match c {
        Confidence::Unknown => tr!("info-sure-unknown"),
        Confidence::Guessed => tr!("info-sure-guessed"),
        Confidence::Certain => tr!("info-sure-file"),
        Confidence::User => tr!("info-sure-user"),
    }
}

fn time_base(
    ui: &mut Ui,
    app: &mut App,
    ds: &Dataset,
    key: SeriesKey,
    s: &SeriesInfo,
    tb: &TimeBase,
) {
    let unclear = tb.confidence.needs_attention();
    let made = app.result(key.file).is_some();
    let (row, body) = carbon::accordion(tr!("info-time")).shared("time").show(ui, |ui| {
        if unclear {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (r, _) = ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
                carbon::paint_warning(ui.painter(), r, carbon::of(ui));
                issues_link(ui, tr!("info-time-see"));
            });
            ui.add_space(4.0);
        }
        let handle = app.handle_of(key.file);
        let times = handle.as_ref().and_then(|h| match &tb.kind {
            TimeKind::Uniform { .. } | TimeKind::Counted { index: None, .. } => h.time(tb.id).ok(),
            // Read already, or cheap to: only what is cached is shown.
            _ if h.is_cached(s.id) => h.time(tb.id).ok(),
            _ => None,
        });
        table(ui, |ui| {
            row(ui, tr!("info-name"), tb.name.as_str());
            match &tb.kind {
                TimeKind::Uniform { start, step } => {
                    let text = tr!(
                        "info-time-uniform",
                        start = text::number(*start),
                        step = text::number(*step)
                    );
                    nrow(ui, tr!("info-time-from"), &text);
                }
                TimeKind::Counted { index, start, step } => {
                    let of =
                        index.map(|id| app.series_name(SeriesKey { file: key.file, series: id }));
                    let of = of.map_or_else(|| tr!("info-time-row").to_owned(), |n| n.to_string());
                    let (start, step) = (text::number(*start), text::number(*step));
                    let text = tr!("info-time-count", start = start, index = of, step = step);
                    nrow(ui, tr!("info-time-from"), &text);
                }
                TimeKind::Series(id) => {
                    let name = app.series_name(SeriesKey { file: key.file, series: *id });
                    name_row(ui, tr!("info-time-from"), &Name::around("info-time-values", &name));
                }
                TimeKind::Source => row(ui, tr!("info-time-from"), tr!("info-time-stamps")),
            }
            row(ui, tr!("info-time-measures"), quantity(tb.quantity));
            let unit = units::shown(tb.unit.label());
            if !unit.is_empty() {
                row(ui, tr!("info-unit"), unit);
            }
            if !made {
                // A result's is its source's, or the script's.
                row(ui, tr!("info-time-sure"), confidence(tb.confidence));
            }
            if let Some(n) = &tb.note {
                row(ui, tr!("info-time-note"), text::quoted(n));
            }
            nrow(ui, tr!("info-samples"), &tb.len.to_string());
            if let Some(t) = &times {
                if let (Some(a), Some(b)) = (t.first(), t.last()) {
                    let time = tb.quantity == Quantity::Time;
                    let only_seconds = app.settings.only_seconds;
                    let say = |x: f64| match time {
                        true => text::time(x, only_seconds),
                        false => text::number(x),
                    };
                    nrow(ui, tr!("info-time-range"), &format!("{} … {}", say(a), say(b)));
                    if tb.len > 1 {
                        let step = (b - a) / (tb.len - 1) as f64;
                        // A length of time, not a time: in seconds either way.
                        let step = if time { text::time(step, true) } else { text::number(step) };
                        nrow(ui, tr!("info-time-step"), &step);
                    }
                }
            }
            let users = app.counted.sharing;
            if users > 1 {
                nrow(ui, tr!("info-time-shared"), &tr!("info-time-shared-by", users = users));
            }
            if let Some(start) = ds.start_time_ns {
                nrow(ui, tr!("info-time-recorded"), &format_utc_ns(start));
            }
        });
        // Set by hand, it can be given back; the file's own is put back as it was.
        if tb.original.is_some()
            && ui
                .add(Button::ghost(tr!("info-time-back")).size(Size::Xs))
                .hint(tr!("info-time-back.hint"))
                .clicked()
        {
            app.act(Action::SetTime(key.file, tb.id, TimeOverride::Reset));
        }
    });
    app.inspector.folds[1] = Some((row.rect, body.is_some()));
}

fn time_editor(ui: &mut Ui, app: &mut App, ds: &Dataset, key: SeriesKey, tb: &TimeBase) {
    let id = ui.scope_id().with(("time editor", key.file, tb.id.0));
    let (candidates, indices) = (app.counted.candidates.clone(), app.counted.indices.clone());
    let mut edit = ui.data_mut(|d| d.get_temp::<TimeEdit>(id)).unwrap_or_else(|| {
        let (start, step) = match tb.kind {
            TimeKind::Uniform { start, step } if tb.quantity == Quantity::Time => (start, step),
            TimeKind::Counted { start, step, .. } => (start, step),
            _ => (0.0, 0.001),
        };
        let from = match tb.kind {
            TimeKind::Counted { .. } => TimeFrom::Index,
            TimeKind::Series(_) | TimeKind::Source if !candidates.is_empty() => TimeFrom::Series,
            _ => TimeFrom::Start,
        };
        let index = match tb.kind {
            TimeKind::Counted { index, .. } => index,
            // What is called one is one.
            _ => indices.first().copied().filter(|id| ds.is_called_index(*id)),
        };
        TimeEdit { from, start, step, index, series: candidates.first().copied() }
    });
    let called = |id: SeriesId| app.series_name(SeriesKey { file: key.file, series: id });
    let with_unit = |id: SeriesId| {
        let unit = ds.series(id).map_or("", |s| s.unit.label());
        called(id).with(&units::in_brackets(unit))
    };
    carbon::helper(ui, tr!("info-time-applies", n = app.counted.sharing));
    let mut drawn = TimeDrawn::default();
    let even = carbon::radio_value(ui, &mut edit.from, TimeFrom::Start, tr!("info-time-even"));
    drawn.from[0] = Some(even.rect);
    if edit.from == TimeFrom::Start {
        table(ui, |ui| steps(ui, &mut edit));
    }
    let counted =
        carbon::radio_value(ui, &mut edit.from, TimeFrom::Index, tr!("info-time-counted"));
    drawn.from[1] = Some(counted.hint(tr!("info-time-counted.hint")).rect);
    if edit.from == TimeFrom::Index {
        table(ui, |ui| {
            cells(ui, carbon::key(ui, tr!("info-time-index")), FIELD, |ui| {
                let row = || Name::from(tr!("info-time-row"));
                let label = edit.index.map_or_else(row, called);
                let list = carbon::Dropdown::new(("time index", key), named(&label));
                let list = list.width(ui.available_width().min(200.0)).font(VALUE);
                let list = list.show(ui, |ui| {
                    carbon::long_list(ui, indices.len() + 1, |ui, i| {
                        let of = i.checked_sub(1).map(|i| indices[i]);
                        let text = of.map_or_else(row, with_unit);
                        carbon::option(ui, &mut edit.index, of, named(&text));
                    });
                });
                drawn.index = Some(list.rect);
            });
            steps(ui, &mut edit);
        });
        carbon::helper(ui, tr!("info-time-sparse"));
    }
    ui.add_enabled_ui(!candidates.is_empty(), |ui| {
        let series = tr!("info-time-series");
        let series = carbon::radio_value(ui, &mut edit.from, TimeFrom::Series, series);
        drawn.from[2] = Some(series.hint_disabled(tr!("info-time-series.disabled")).rect);
    });
    if edit.from == TimeFrom::Series {
        let label = edit.series.map_or_else(|| "—".into(), called);
        let width = ui.available_width().min(260.0);
        let list = carbon::Dropdown::new(("time series", key), named(&label)).width(width);
        let list = list.font(VALUE);
        list.show(ui, |ui| {
            carbon::long_list(ui, candidates.len(), |ui, i| {
                let text = with_unit(candidates[i]);
                carbon::option(ui, &mut edit.series, Some(candidates[i]), named(&text));
            });
        });
    }
    ui.horizontal(|ui| {
        let (start, step) = (edit.start, edit.step);
        let even = step > 0.0 && step.is_finite() && start.is_finite();
        let change = match edit.from {
            TimeFrom::Start => even.then_some(TimeOverride::Uniform { start, step }),
            TimeFrom::Index => {
                even.then_some(TimeOverride::Counted { index: edit.index, start, step })
            }
            TimeFrom::Series => edit.series.map(TimeOverride::Series),
        };
        let apply = Button::primary(tr!("common-apply")).size(Size::Xs);
        let apply = ui.add_enabled(change.is_some(), apply);
        drawn.apply = Some(apply.rect);
        if let Some(change) = change.filter(|_| apply.clicked()) {
            app.act(Action::SetTime(key.file, tb.id, change));
        }
    });
    app.inspector.time = drawn;
    ui.data_mut(|d| d.insert_temp(id, edit));
}

/// The rows for where a time begins, and how long it is from one sample to the next, or how many
/// there are in a second.
fn steps(ui: &mut Ui, edit: &mut TimeEdit) {
    let start = carbon::number(&mut edit.start).speed(0.01).suffix(" s").max_decimals(9);
    cells(ui, carbon::key(ui, tr!("info-time-start")), FIELD, |ui| number(ui, start));
    let step = carbon::number(&mut edit.step)
        .speed(0.0001)
        .range(1e-12..=1e9)
        .suffix(" s")
        .max_decimals(12);
    cells(ui, carbon::key(ui, tr!("info-time-delta")), FIELD, |ui| number(ui, step));
    let mut rate = 1.0 / edit.step;
    let rate_value =
        carbon::number(&mut rate).speed(1.0).range(1e-9..=1e12).suffix(" Hz").max_decimals(6);
    let (_, set) =
        cells(ui, carbon::key(ui, tr!("info-time-rate")), FIELD, |ui| number(ui, rate_value));
    if set.changed() && rate > 0.0 {
        edit.step = 1.0 / rate;
    }
}

fn metadata<'a>(ui: &mut Ui, meta: impl IntoIterator<Item = (&'a String, &'a MetaValue)>) {
    table(ui, |ui| {
        for (k, v) in meta {
            match v {
                MetaValue::Map(m) => {
                    cells(ui, carbon::key(ui, k), 1.0, |ui| {
                        for (k2, v2) in m {
                            ui.add(egui::Label::new(format!("{k2}: {}", short(v2))).wrap());
                        }
                    });
                }
                v => row(ui, k, short(v)),
            }
        }
    });
}

fn short(v: &MetaValue) -> String {
    let mut s = v.to_string();
    if s.len() > 2000 {
        let cut = (0..=2000).rev().find(|&c| s.is_char_boundary(c)).unwrap_or(0);
        s.truncate(cut);
        s.push('…');
    }
    s
}

// --- a file ------------------------------------------------------------------------------

fn file(ui: &mut Ui, app: &mut App, id: FileId) {
    if app.file(id).is_none() {
        return;
    }
    let name = app.file_name(id);
    title(ui, app, &name);
    below_heading(ui, ("file", id), |ui| file_details(ui, app, id));
}

fn file_details(ui: &mut Ui, app: &mut App, id: FileId) {
    let Some(f) = app.file(id) else { return };
    let ds = f.dataset.clone();
    let status = f.status.clone();
    let name = f.name();
    table(ui, |ui| {
        row(ui, tr!("info-name"), name);
        alias_row(ui, app, Named::File(id));
        let Some(f) = app.file(id) else { return };
        row(ui, tr!("info-path"), f.path.display().to_string());
        if let Some(ds) = &ds {
            let mut format = ds.origin.format.clone();
            if let Some(v) = &ds.origin.format_version {
                format.push(' ');
                format.push_str(v);
            }
            row(ui, tr!("info-format"), format);
            nrow(ui, tr!("info-size"), &text::bytes(ds.origin.size));
            if let Some(start) = ds.start_time_ns {
                nrow(ui, tr!("info-recorded"), &format_utc_ns(start));
            }
            nrow(ui, tr!("info-series"), &ds.series.len().to_string());
            if !ds.groups.is_empty() {
                nrow(ui, tr!("info-groups"), &ds.groups.len().to_string());
            }
            nrow(ui, tr!("info-time-bases"), &ds.time_bases.len().to_string());
            let unclear = ds.time_bases.iter().filter(|t| t.confidence.needs_attention()).count();
            if unclear > 0 {
                cells(ui, carbon::key(ui, tr!("info-unclear-times")), 1.0, |ui| {
                    carbon::warning_label(ui, carbon::num(unclear.to_string()))
                });
            }
        }
        if let Some(h) = &f.handle {
            nrow(ui, tr!("info-in-memory"), &text::bytes(h.cache_bytes() as u64));
        }
        let state = match &status {
            Status::Opening => tr!("info-file-opening").to_owned(),
            Status::Loading => tr!("info-file-reading").to_owned(),
            Status::Ready => tr!("info-file-ready").to_owned(),
            Status::Failed(e) => tr!("info-file-failed", e = e),
        };
        row(ui, tr!("info-state"), state);
    });
    ui.add_space(4.0);
    if ui.add(Button::secondary(tr!("info-file-close")).size(Size::Xs)).clicked() {
        app.act(Action::CloseFile(id));
    }
    ui.add_space(4.0);

    let Some(f) = app.file(id) else { return };
    if f.has_can {
        can_section(ui, app, id);
    }
    let Some(f) = app.file(id) else { return };
    if matches!(f.format(), Some(FileKind::Parquet | FileKind::Csv)) {
        layout_section(ui, app, id);
    }
    let Some(f) = app.file(id) else { return };
    if !f.load_errors.is_empty() {
        let errors = f.load_errors.clone();
        carbon::accordion(tr!("info-file-unread", n = errors.len())).show(ui, |ui| {
            carbon::notification(ui, Severity::Error, |ui| {
                for e in errors.iter().take(200) {
                    ui.label(e);
                }
            });
        });
    }
    if let Some(ds) = &ds {
        if !ds.warnings.is_empty() {
            carbon::accordion(tr!("info-file-warnings", n = ds.warnings.len())).show(ui, |ui| {
                for w in ds.warnings.iter().take(500) {
                    ui.label(text::quoted(w));
                }
            });
        }
        if !ds.metadata.is_empty() {
            let title = tr!("info-metadata-of", n = ds.metadata.len());
            let (row, body) = carbon::accordion(title)
                .shared("metadata")
                .show(ui, |ui| metadata(ui, &ds.metadata));
            app.inspector.folds[2] = Some((row.rect, body.is_some()));
        }
    }
}

fn can_section(ui: &mut Ui, app: &mut App, id: FileId) {
    let Some(f) = app.file(id) else { return };
    let busy = f.dbc_busy;
    let embedded: Vec<(String, std::sync::Arc<Vec<u8>>)> = f.embedded_dbcs.clone();
    let applied: Vec<String> = f.dbcs.iter().map(|d| d.name.clone()).collect();
    carbon::accordion(tr!("info-can")).default_open(true).show(ui, |ui| {
        ui.label(tr!("info-can.hint"));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, Button::primary(tr!("info-can-load")).size(Size::Xs)).clicked()
            {
                app.act(Action::DbcDialog(id));
            }
            if busy {
                ui.add(carbon::spinner(ui, 16.0));
                carbon::helper(ui, tr!("info-can-decoding"));
            }
        });
        if !embedded.is_empty() {
            ui.add_space(4.0);
            ui.label(carbon::key(ui, tr!("info-can-attached")));
            for (name, bytes) in &embedded {
                ui.horizontal(|ui| {
                    ui.label(name);
                    let done = applied.contains(name);
                    let apply = Button::ghost(if done {
                        tr!("info-can-applied")
                    } else {
                        tr!("info-can-apply")
                    })
                    .size(Size::Xs);
                    if ui.add_enabled(!busy && !done, apply).clicked() {
                        app.act(Action::ApplyDbc(
                            id,
                            name.clone(),
                            DbcSource::Bytes(bytes.clone()),
                        ));
                    }
                });
            }
        }
        let Some(f) = app.file(id) else { return };
        for d in &f.dbcs {
            ui.separator();
            ui.label(RichText::new(&d.name).font(carbon::semibold(VALUE)));
            table(ui, |ui| {
                nrow(ui, tr!("info-can-messages"), &d.report.messages.to_string());
                nrow(ui, tr!("info-can-signals"), &d.report.signals.to_string());
                nrow(ui, tr!("info-can-frames"), &d.report.frames_decoded.to_string());
                if d.report.never_present > 0 {
                    nrow(
                        ui,
                        tr!("info-can-never"),
                        &tr!("info-can-never-n", n = d.report.never_present),
                    );
                }
            });
            if !d.report.unknown.is_empty() {
                carbon::accordion(tr!("info-can-unknown", n = d.report.unknown.len()))
                    .id_salt(("unknown", id, &d.name))
                    .show(ui, |ui| {
                        table(ui, |ui| {
                            for (ident, extended, count) in d.report.unknown.iter().take(100) {
                                let k = if *extended {
                                    tr!("info-can-extended", ident = format!("{:08X}", ident))
                                } else {
                                    format!("0x{ident:03X}")
                                };
                                let frames = tr!("info-can-count", count = count);
                                let job =
                                    carbon::numbers_in(&frames, VALUE, carbon::of(ui).text_primary);
                                cells(ui, carbon::num(k), 0.0, |ui| ui.label(job));
                            }
                        });
                    });
            }
        }
    });
}

fn layout_section(ui: &mut Ui, app: &mut App, id: FileId) {
    let Some(f) = app.file(id) else { return };
    let Some(ds) = f.dataset.clone() else { return };
    let columns: Vec<String> = match ds.metadata.get("columns") {
        Some(MetaValue::List(c)) => {
            c.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
        }
        _ => Vec::new(),
    };
    let detected = ds.metadata.get("layout").map(|v| v.to_string()).unwrap_or_default();
    let key = ui.scope_id().with(("table layout", id));
    let mut edit = ui
        .data_mut(|d| d.get_temp::<LayoutEdit>(key))
        .unwrap_or_else(|| initial_layout(f, &columns));
    carbon::accordion(tr!("info-layout")).default_open(false).show(ui, |ui| {
        ui.label(tr!("info-layout-is", detected = detected));
        carbon::helper(ui, tr!("info-layout.hint"));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            carbon::radio_value(ui, &mut edit.long, false, tr!("info-layout-wide"));
            carbon::radio_value(ui, &mut edit.long, true, tr!("info-layout-long"));
        });
        let pick = |ui: &mut Ui, label: &str, value: &mut String, optional: bool| {
            let selected = if value.is_empty() { "—".to_owned() } else { value.clone() };
            let none = optional.then(|| (String::new(), "—".to_owned()));
            let values = none.into_iter().chain(columns.iter().map(|c| (c.clone(), c.clone())));
            cells(ui, carbon::key(ui, label), FIELD, |ui| {
                let width = ui.available_width().min(180.0);
                dropdown(ui, (label, id), value, selected, values, width);
            });
        };
        table(ui, |ui| {
            if edit.long {
                pick(ui, tr!("info-layout-name"), &mut edit.name, false);
                pick(ui, tr!("info-layout-time"), &mut edit.time, false);
                pick(ui, tr!("info-layout-value"), &mut edit.value, false);
                pick(ui, tr!("info-layout-unit"), &mut edit.unit, true);
            } else {
                pick(ui, tr!("info-layout-time"), &mut edit.time, true);
            }
        });
        let layout = if edit.long {
            (!edit.name.is_empty() && !edit.time.is_empty() && !edit.value.is_empty()).then(|| {
                tsio::Layout::Long {
                    name: edit.name.clone(),
                    time: edit.time.clone(),
                    value: edit.value.clone(),
                    unit: (!edit.unit.is_empty()).then(|| edit.unit.clone()),
                }
            })
        } else {
            Some(tsio::Layout::Wide { time: (!edit.time.is_empty()).then(|| edit.time.clone()) })
        };
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    layout.is_some(),
                    Button::primary(tr!("info-layout-read")).size(Size::Xs),
                )
                .hint(tr!("info-layout-read.hint"))
                .clicked()
            {
                if let Some(layout) = layout.clone() {
                    app.act(Action::Reopen(id, layout));
                }
            }
            if ui
                .add(Button::secondary(tr!("info-layout-detect")).size(Size::Xs))
                .hint(tr!("info-layout-detect.hint"))
                .clicked()
            {
                app.act(Action::Reopen(id, tsio::Layout::Auto));
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(key, edit));
}

fn initial_layout(f: &OpenFile, columns: &[String]) -> LayoutEdit {
    let mut edit = LayoutEdit::default();
    match &f.options.layout {
        tsio::Layout::Long { name, time, value, unit } => {
            edit.long = true;
            edit.name = name.clone();
            edit.time = time.clone();
            edit.value = value.clone();
            edit.unit = unit.clone().unwrap_or_default();
        }
        tsio::Layout::Wide { time } => edit.time = time.clone().unwrap_or_default(),
        tsio::Layout::Auto => {
            let detected =
                f.dataset.as_ref().and_then(|d| d.metadata.get("layout")).map(|v| v.to_string());
            edit.long = detected.as_deref().is_some_and(|d| d.starts_with("long"));
            // `long: name "n", time "t", value "v", unit "u"`: take the names back out.
            if let Some(d) = detected.filter(|_| edit.long) {
                let names: Vec<&str> = d.split('"').skip(1).step_by(2).collect();
                edit.name = names.first().map(|s| s.to_string()).unwrap_or_default();
                edit.time = names.get(1).map(|s| s.to_string()).unwrap_or_default();
                edit.value = names.get(2).map(|s| s.to_string()).unwrap_or_default();
                edit.unit = names.get(3).map(|s| s.to_string()).unwrap_or_default();
            } else if let Some(t) = columns.iter().find(|c| {
                f.dataset.as_ref().is_some_and(|d| d.time_bases.iter().any(|tb| tb.name == **c))
            }) {
                edit.time = t.clone();
            }
        }
    }
    edit
}

// --- a group -------------------------------------------------------------------------------

fn group(ui: &mut Ui, app: &mut App, file: FileId, gid: GroupId) {
    let Some(ds) = app.dataset(file).cloned() else { return };
    let Some(g) = ds.group(gid) else { return };
    title(ui, app, &Name::from(&g.name));
    below_heading(ui, ("group", file, gid.0), |ui| group_details(ui, app, &ds, file, gid));
}

fn group_details(ui: &mut Ui, app: &mut App, ds: &Dataset, file: FileId, gid: GroupId) {
    let Some(g) = ds.group(gid) else { return };
    let members = app.counted.members.clone();
    table(ui, |ui| {
        let path = group_path(ds, g.parent);
        if !path.is_empty() {
            row(ui, tr!("info-group-in"), path);
        }
        row(
            ui,
            tr!("info-group-kind"),
            tr!("info-kind-group", kind = format!("{:?}", g.kind).to_lowercase()),
        );
        nrow(ui, tr!("info-series"), &app.counted.series.to_string());
        if let Some(c) = &g.comment {
            row(ui, tr!("info-comment"), c.as_str());
        }
    });
    plot_members(ui, app, &members);
    metadata_of(ui, app, file, Item::Group(gid), &g.metadata);
}

/// What plots the series of a group: all in one, or each on its own.
fn plot_members(ui: &mut Ui, app: &mut App, members: &[SeriesKey]) {
    if members.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if ui
            .add(Button::primary(tr!("info-group-plot-all", n = members.len())).size(Size::Xs))
            .hint(tr!("info-group-plot-all.hint"))
            .clicked()
        {
            let mode = app.settings.grouped.over_time;
            app.act(Action::PlotGroup(members.to_vec(), mode));
        }
        let each = ui.add(Button::secondary(tr!("info-group-plot-each")).size(Size::Xs));
        if each.hint(tr!("info-group-plot-each.hint")).clicked() {
            for k in members {
                app.act(Action::Plot(*k));
            }
        }
    });
}

/// The series of several files that are called the same, or those of them in the same groups, as the
/// inverted tree has them under one row.
fn together(ui: &mut Ui, app: &mut App, picked: &Picked) {
    let Some(&first) = picked.below.first() else { return };
    title(ui, app, &app.called(Called::Series(first)).0.as_str().into());
    below_heading(ui, ("together", picked.node), |ui| {
        table(ui, |ui| {
            // As far as the way there goes: the innermost are the first on it.
            let groups = app.groups_of(first.into());
            let from = groups.len().saturating_sub(picked.depth);
            if from < groups.len() {
                row(ui, tr!("info-group"), groups[from..].join(WITHIN));
            }
            nrow(ui, tr!("info-series"), &picked.below.len().to_string());
            let mut files: Vec<FileId> = picked.below.iter().map(|k| app.root(k.file)).collect();
            files.sort_unstable();
            files.dedup();
            let files: Vec<Name> = files.into_iter().map(|id| app.file_name(id)).collect();
            name_row(ui, tr!("info-files"), &Name::list(&files, 8));
        });
        let info = |key: &SeriesKey| app.info(*key).is_some_and(|s| !s.is_master);
        let members = picked.below.iter().copied().filter(|k| app.drawable(*k) && info(k));
        let members: Vec<SeriesKey> = members.collect();
        plot_members(ui, app, &members);
    });
}
