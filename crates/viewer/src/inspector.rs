//! The right panel: what is selected on the left, in detail. For a series, under its name:
//! the transform of its plot ("Transform Data": shift, offset, scale), everything known about
//! it ("Information"), and what is wrong with it ("Issues", only when something is: for now,
//! a time the file left unclear, and the editor that sets it). For a file, its header, its
//! warnings, DBC decoding and the Parquet layout.
//!
//! The name stays at the top whatever the panel's height; what is under it scrolls. A series'
//! Transform Data and Information scroll apart: when they do not fit, the Information gives
//! up its room first, and Transform Data scrolls only once the Information is down to
//! [`INFO_LEAST`].

use std::sync::Arc;

use egui::{Grid, RichText, Ui};
use tsmodel::{
    meta::format_utc_ns, Confidence, Dataset, GroupId, MetaValue, Metadata, Quantity, SeriesInfo,
    TimeBase, TimeKind, TimeOverride, UcumStatus, Values,
};

use crate::app::{Action, App, Selection, Transform};
use crate::chrome;
use crate::files::{DbcSource, FileId, OpenFile, SeriesKey, Status};
use crate::layout::GroupMode;
use crate::text;

/// What the time-base editor holds between frames.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeEdit {
    pub uniform: bool,
    pub start: f64,
    pub step: f64,
    pub series: Option<tsmodel::SeriesId>,
}

/// What the Parquet layout editor holds between frames.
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

/// Where a series' parts were drawn last frame, for the tests: its name, and for Transform
/// Data and Information what their scroll areas show and how tall what is in them is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drawn {
    pub title: Option<egui::Rect>,
    pub transform: Option<(egui::Rect, f32)>,
    pub information: Option<(egui::Rect, f32)>,
}

pub fn show(ui: &mut Ui, app: &mut App) {
    app.inspector = Drawn::default();
    match app.selection {
        Selection::None => {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.weak("Select a file or a time series on the left to see its details here.");
            });
        }
        Selection::Series(key) => series(ui, app, key),
        Selection::File(id) => file(ui, app, id),
        Selection::Group(id, g) => group(ui, app, id, g),
    }
}

fn heading(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add_space(4.0);
    ui.add(egui::Label::new(RichText::new(text).heading()).wrap())
}

/// What is under a heading, filling the rest of the panel and scrolling when it does not fit.
fn below_heading(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    add: impl FnOnce(&mut Ui),
) {
    ui.add_space(2.0);
    egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, add);
}

/// A section's header: a line, and its title under it.
fn section_header(ui: &mut Ui, title: &str) -> egui::Response {
    ui.add_space(2.0);
    ui.separator();
    let header = ui.label(RichText::new(title).strong().size(15.0));
    ui.add_space(2.0);
    header
}

/// A part of the panel under a header of its own, a line above it.
fn section(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) -> egui::Response {
    let header = section_header(ui, title);
    add(ui);
    ui.add_space(4.0);
    header
}

/// Set for a frame by the link to the Issues, which can be out of sight below.
fn jump_to_issues() -> egui::Id {
    egui::Id::unique("inspector: jump to the issues")
}

fn row(ui: &mut Ui, key: &str, value: impl Into<egui::WidgetText>) {
    ui.weak(key);
    ui.add(egui::Label::new(value).wrap());
    ui.end_row();
}

fn grid(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut Ui)) {
    Grid::new(id).num_columns(2).spacing([12.0, 4.0]).striped(true).show(ui, add);
}

// --- a series ----------------------------------------------------------------------------

fn series(ui: &mut Ui, app: &mut App, key: SeriesKey) {
    let Some(ds) = app.dataset(key.file).cloned() else { return };
    let Some(s) = ds.series(key.series) else { return };
    let title = heading(ui, &s.name);
    app.inspector.title = Some(title.rect);
    if s.dtype.is_plottable() {
        // A right click on the name, as on its plot: its Plot Settings.
        let title = title.interact(egui::Sense::click());
        let style = app.style(key);
        let mut changed = None;
        egui::Popup::context_menu(&title)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.menu_button("Plot Settings", |ui| {
                    changed = crate::style::options_menu(ui, style, Some(s.dtype));
                });
            });
        if let Some(style) = changed {
            app.act(Action::SetStyle(key, style));
        }
    }

    // Transform Data as tall as it is, unless that leaves the Information less than its
    // least: then it scrolls too. Each header stays above what scrolls under it.
    let top = ui.cursor().min.y;
    section_header(ui, "Transform Data");
    let header_h = ui.cursor().min.y - top;
    // Below it: a gap, the Information's header (as tall as this one) and its least.
    let gap = ui.spacing().item_spacing.y + 4.0;
    let room = ui.available_height() - gap - header_h - INFO_LEAST;
    let top = ui.cursor().min.y;
    let shown = egui::ScrollArea::vertical()
        .id_salt(("transform", key))
        .max_height(room.max(40.0))
        .auto_shrink([false, true])
        .show(ui, |ui| transform(ui, app, key, s));
    // Its inner rectangle is what it may take; it shrinks to what it holds.
    let bottom = ui.cursor().min.y - ui.spacing().item_spacing.y;
    let taken = egui::Rect::from_x_y_ranges(shown.inner_rect.x_range(), top..=bottom);
    app.inspector.transform = Some((taken, shown.content_size.y));
    ui.add_space(4.0);
    section_header(ui, "Information");
    let scroll = egui::ScrollArea::vertical().id_salt(("information", key)).auto_shrink(false);
    let shown = scroll.show(ui, |ui| {
        information(ui, app, &ds, key, s);
        ui.add_space(4.0);
        if let Some(tb) = ds.time_base(s.time_base).filter(|t| t.confidence.needs_attention()) {
            let header = section(ui, &format!("Issues {}", chrome::WARN), |ui| {
                time_issue(ui, app, &ds, key, tb)
            });
            if ui.ctx().data_mut(|d| d.remove_temp::<bool>(jump_to_issues())).unwrap_or(false) {
                header.scroll_to_me(Some(egui::Align::Min));
            }
            ui.separator();
        }
    });
    app.inspector.information = Some((shown.inner_rect, shown.content_size.y));
}

/// The time of a series the file leaves unclear: what is known, and the editor that sets it.
/// Once it is set, the issue is gone, and so is this.
fn time_issue(ui: &mut Ui, app: &mut App, ds: &Dataset, key: SeriesKey, tb: &TimeBase) {
    ui.colored_label(
        chrome::warn_colour(ui),
        format!(
            "The time could not be clearly identified: {}. Check it, and set it below if it \
             is wrong.",
            tb.note.as_deref().unwrap_or(confidence(tb.confidence))
        ),
    );
    ui.add_space(4.0);
    time_editor(ui, app, ds, key, tb);
}

fn transform(ui: &mut Ui, app: &mut App, key: SeriesKey, s: &SeriesInfo) {
    let mut t = app.transform(key);
    let before = t;
    let unit = s.unit.label().to_owned();
    grid(ui, ("transform", key), |ui| {
        ui.label("Shift").on_hover_text("Moves the series along the time axis: t' = t + shift");
        ui.add(egui::DragValue::new(&mut t.shift).speed(0.01).suffix(" s").max_decimals(9));
        ui.end_row();
        ui.label("Offset").on_hover_text(
            "Moves the series up and down, before scaling: y' = (y + offset) · scale",
        );
        let suffix = if unit.is_empty() { String::new() } else { format!(" {unit}") };
        ui.add(egui::DragValue::new(&mut t.offset).speed(0.01).suffix(suffix).max_decimals(9));
        ui.end_row();
        ui.label("Scale")
            .on_hover_text("Multiplies the values, after the offset: y' = (y + offset) · scale");
        ui.add(egui::DragValue::new(&mut t.scale).speed(0.001).max_decimals(9));
        ui.end_row();
    });
    ui.horizontal(|ui| {
        if ui.add_enabled(!t.is_identity(), egui::Button::new("Reset")).clicked() {
            t = Transform::default();
        }
        ui.weak("Applied in order: shift, offset, scale.");
    });
    if !t.shift.is_finite() || !t.offset.is_finite() || !t.scale.is_finite() {
        t = before;
    }
    if t != before {
        app.act(Action::SetTransform(key, t));
    }
    if !app.pane.model.contains(key) {
        ui.weak("Takes effect when the series is plotted.");
    }
}

fn group_path(ds: &Dataset, g: Option<GroupId>) -> String {
    let mut path = Vec::new();
    let mut g = g;
    while let Some(id) = g {
        let Some(group) = ds.group(id) else { break };
        path.push(group.name.clone());
        g = group.parent;
    }
    path.reverse();
    path.join(" › ")
}

fn ucum_text(status: UcumStatus) -> &'static str {
    match status {
        UcumStatus::None => "no unit",
        UcumStatus::Exact => "as written",
        UcumStatus::Mapped => "mapped from the file's spelling",
        UcumStatus::Annotated => "not understood: kept as an annotation",
        UcumStatus::Unknown => "not understood",
    }
}

fn information(ui: &mut Ui, app: &mut App, ds: &Dataset, key: SeriesKey, s: &SeriesInfo) {
    let handle = app.file(key.file).and_then(|f| f.handle.clone());
    let stats = handle.as_ref().and_then(|h| h.stats(key.series));
    grid(ui, ("info", key), |ui| {
        row(ui, "Name", s.name.as_str());
        if let Some(f) = app.file(key.file) {
            row(ui, "File", f.name());
        }
        let path = group_path(ds, s.group);
        if !path.is_empty() {
            row(ui, "Group", path);
        }
        row(ui, "Unit", s.unit.raw.clone().unwrap_or_else(|| "—".into()));
        if s.unit.status != UcumStatus::None {
            row(
                ui,
                "UCUM",
                format!("{} ({})", s.unit.ucum.as_deref().unwrap_or("—"), ucum_text(s.unit.status)),
            );
        }
        row(ui, "Type", s.dtype.name());
        row(ui, "Samples", s.len.to_string());
        if let Some(st) = stats {
            row(ui, "Minimum", text::number(st.min));
            row(ui, "Maximum", text::number(st.max));
            row(ui, "Mean", text::number(st.mean));
            if st.valid != st.count {
                row(ui, "Valid", format!("{} of {}", st.valid, st.count));
            }
        } else if s.dtype.is_plottable() {
            row(ui, "Statistics", RichText::new("when read").weak());
        }
        if s.has_invalidation {
            row(ui, "Invalid samples", "may occur (drawn as gaps)");
        }
        if let Some(c) = &s.conversion {
            row(ui, "Conversion", c.as_str());
        }
        if let Some(c) = &s.comment {
            row(ui, "Comment", c.as_str());
        }
        if s.is_master {
            row(ui, "Role", "the time (master) of its group");
        }
        if let Some(p) = s.parent.and_then(|p| ds.series(p)) {
            row(ui, "Part of", p.name.as_str());
        }
        if !s.children.is_empty() {
            let names: Vec<&str> =
                s.children.iter().filter_map(|c| ds.series(*c)).map(|c| c.name.as_str()).collect();
            row(ui, "Parts", names.join(", "));
        }
    });
    if !s.dtype.is_plottable() {
        if let Some(h) = &handle {
            preview(ui, h, key, s);
        }
    }

    ui.add_space(6.0);
    if let Some(tb) = ds.time_base(s.time_base) {
        time_base(ui, app, ds, key, s, tb);
    }
    if let Some(table) = &s.value_table {
        egui::CollapsingHeader::new(format!("Value table ({})", table.entries.len()))
            .id_salt(("values", key))
            .show(ui, |ui| {
                grid(ui, ("value table", key), |ui| {
                    for (lo, hi, t) in table.entries.iter().take(500) {
                        let k = if lo == hi {
                            text::number(*lo)
                        } else {
                            format!("{} … {}", text::number(*lo), text::number(*hi))
                        };
                        row(ui, &k, t.as_str());
                    }
                    if let Some(d) = &table.default {
                        row(ui, "otherwise", d.as_str());
                    }
                });
            });
    }
    if !s.metadata.is_empty() {
        egui::CollapsingHeader::new(format!("Metadata ({})", s.metadata.len()))
            .id_salt(("meta", key))
            .default_open(true)
            .show(ui, |ui| metadata(ui, ("series meta", key), &s.metadata));
    }
}

/// The first samples of a series that cannot be drawn (text, bytes).
fn preview(ui: &mut Ui, handle: &tsmodel::DatasetHandle, key: SeriesKey, s: &SeriesInfo) {
    let n = s.len.min(20);
    if n == 0 {
        return;
    }
    egui::CollapsingHeader::new("First samples").id_salt(("preview", key)).show(ui, |ui| {
        // Read once, not every frame: a range of a compressed column is a page decoded.
        let id = egui::Id::unique(("preview samples", key));
        let read = ui.data(|d| d.get_temp::<Arc<tsmodel::Result<Values>>>(id));
        let read = read.unwrap_or_else(|| {
            let read = Arc::new(handle.series_range(key.series, 0..n));
            ui.data_mut(|d| d.insert_temp(id, read.clone()));
            read
        });
        match read.as_ref() {
            Ok(v) => grid(ui, ("preview grid", key), |ui| {
                for i in 0..v.len() {
                    let mut t = v.format(i);
                    if t.len() > 200 {
                        let cut = (0..=200).rev().find(|&c| t.is_char_boundary(c)).unwrap_or(0);
                        t.truncate(cut);
                        t.push('…');
                    }
                    row(ui, &i.to_string(), RichText::new(t).monospace());
                }
            }),
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e.to_string());
            }
        }
    });
}

fn quantity(q: Quantity) -> &'static str {
    match q {
        Quantity::Time => "time",
        Quantity::Angle => "angle",
        Quantity::Distance => "distance",
        Quantity::Index => "sample index",
        Quantity::Other => "other",
    }
}

fn confidence(c: Confidence) -> &'static str {
    match c {
        Confidence::Unknown => "unknown: the sample index stands in",
        Confidence::Guessed => "guessed",
        Confidence::Certain => "given by the file",
        Confidence::User => "set by you",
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
    let title = if unclear { format!("Time {}", chrome::WARN) } else { "Time".to_owned() };
    egui::CollapsingHeader::new(RichText::new(title).strong())
        .id_salt(("time", key))
        .default_open(true)
        .show(ui, |ui| {
            if unclear {
                let link = ui.link(
                    RichText::new("Unclear: see Issues below.").color(chrome::warn_colour(ui)),
                );
                if link.on_hover_text("Go to the Issues").clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(jump_to_issues(), true));
                }
            }
            let handle = app.file(key.file).and_then(|f| f.handle.clone());
            let times = handle.as_ref().and_then(|h| match &tb.kind {
                TimeKind::Uniform { .. } => h.time(tb.id).ok(),
                // Read already, or cheap to: only what is cached is shown.
                _ if h.is_cached(s.id) => h.time(tb.id).ok(),
                _ => None,
            });
            grid(ui, ("time grid", key), |ui| {
                row(ui, "Name", tb.name.as_str());
                let kind = match &tb.kind {
                    TimeKind::Uniform { start, step } => {
                        format!(
                            "evenly spaced: from {} every {}",
                            text::number(*start),
                            text::number(*step)
                        )
                    }
                    TimeKind::Series(id) => {
                        format!("the values of {}", ds.series(*id).map_or("?", |s| s.name.as_str()))
                    }
                    TimeKind::Source => "time stamps read with the series".to_owned(),
                };
                row(ui, "From", kind);
                row(ui, "Measures", quantity(tb.quantity));
                let unit = tb.unit.label();
                if !unit.is_empty() {
                    row(ui, "Unit", unit);
                }
                row(ui, "Certainty", confidence(tb.confidence));
                if let Some(n) = &tb.note {
                    row(ui, "Note", n.as_str());
                }
                row(ui, "Samples", tb.len.to_string());
                if let Some(t) = &times {
                    if let (Some(a), Some(b)) = (t.first(), t.last()) {
                        row(ui, "Range", format!("{} … {}", text::number(a), text::number(b)));
                        if tb.len > 1 {
                            row(ui, "Mean step", text::number((b - a) / (tb.len - 1) as f64));
                        }
                    }
                }
                let users = ds.users_of(tb.id);
                if users > 1 {
                    row(ui, "Shared by", format!("{users} series"));
                }
                if let Some(start) = ds.start_time_ns {
                    row(ui, "Recording start", format_utc_ns(start));
                }
            });
            // Set by hand, it can be given back; the file's own is put back as it was.
            if tb.original.is_some()
                && ui
                    .button("Back to the file's time")
                    .on_hover_text("Undo the time set here")
                    .clicked()
            {
                app.act(Action::SetTime(key.file, tb.id, TimeOverride::Reset));
            }
        });
}

fn time_editor(ui: &mut Ui, app: &mut App, ds: &Dataset, key: SeriesKey, tb: &TimeBase) {
    let id = ui.scope_id().with(("time editor", key.file, tb.id.0));
    let candidates: Vec<&SeriesInfo> = ds
        .time_candidates(tb.id)
        .into_iter()
        .filter_map(|c| ds.series(c))
        .filter(|c| c.id != key.series || ds.users_of(tb.id) > 1)
        .collect();
    let mut edit = ui.data_mut(|d| d.get_temp::<TimeEdit>(id)).unwrap_or_else(|| {
        let (start, step) = match tb.kind {
            TimeKind::Uniform { start, step } if tb.quantity == Quantity::Time => (start, step),
            _ => (0.0, 0.001),
        };
        TimeEdit {
            uniform: candidates.is_empty() || matches!(tb.kind, TimeKind::Uniform { .. }),
            start,
            step,
            series: candidates.first().map(|c| c.id),
        }
    });
    ui.weak(format!("Applies to all {} series that share this time.", ds.users_of(tb.id)));
    ui.radio_value(&mut edit.uniform, true, "Evenly spaced");
    ui.add_enabled_ui(edit.uniform, |ui| {
        grid(ui, ("uniform", key), |ui| {
            ui.label("Start");
            ui.add(egui::DragValue::new(&mut edit.start).speed(0.01).suffix(" s").max_decimals(9));
            ui.end_row();
            ui.label("Step Δt");
            ui.add(
                egui::DragValue::new(&mut edit.step)
                    .speed(0.0001)
                    .range(1e-12..=1e9)
                    .suffix(" s")
                    .max_decimals(12),
            );
            ui.end_row();
            ui.label("Rate");
            let mut rate = 1.0 / edit.step;
            if ui
                .add(
                    egui::DragValue::new(&mut rate)
                        .speed(1.0)
                        .range(1e-9..=1e12)
                        .suffix(" Hz")
                        .max_decimals(6),
                )
                .changed()
                && rate > 0.0
            {
                edit.step = 1.0 / rate;
            }
            ui.end_row();
        });
    });
    ui.add_enabled_ui(!candidates.is_empty(), |ui| {
        ui.radio_value(&mut edit.uniform, false, "The values of another series")
            .on_disabled_hover_text("No numeric series of the same length shares this time");
    });
    if !edit.uniform {
        let label = edit.series.and_then(|id| ds.series(id)).map_or("—", |s| s.name.as_str());
        egui::ComboBox::from_id_salt(("time series", key))
            .selected_text(label)
            .width(ui.available_width().min(260.0))
            .show_ui(ui, |ui| {
                for c in &candidates {
                    ui.selectable_value(&mut edit.series, Some(c.id), c.label());
                }
            });
    }
    ui.horizontal(|ui| {
        let change = if edit.uniform {
            (edit.step > 0.0 && edit.step.is_finite() && edit.start.is_finite())
                .then_some(TimeOverride::Uniform { start: edit.start, step: edit.step })
        } else {
            edit.series.map(TimeOverride::Series)
        };
        if ui.add_enabled(change.is_some(), egui::Button::new("Apply")).clicked() {
            if let Some(change) = change {
                app.act(Action::SetTime(key.file, tb.id, change));
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(id, edit));
}

fn metadata(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, meta: &Metadata) {
    grid(ui, id, |ui| {
        for (k, v) in meta {
            match v {
                MetaValue::Map(m) => {
                    ui.weak(k);
                    ui.vertical(|ui| {
                        for (k2, v2) in m {
                            ui.label(format!("{k2}: {}", short(v2)));
                        }
                    });
                    ui.end_row();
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
    let Some(f) = app.file(id) else { return };
    heading(ui, &f.name());
    below_heading(ui, ("file", id), |ui| file_details(ui, app, id));
}

fn file_details(ui: &mut Ui, app: &mut App, id: FileId) {
    let Some(f) = app.file(id) else { return };
    let ds = f.dataset.clone();
    let status = f.status.clone();
    grid(ui, ("file", id), |ui| {
        row(ui, "Path", f.path.display().to_string());
        if let Some(ds) = &ds {
            let mut format = ds.origin.format.clone();
            if let Some(v) = &ds.origin.format_version {
                format.push(' ');
                format.push_str(v);
            }
            row(ui, "Format", format);
            row(ui, "Size", text::bytes(ds.origin.size));
            if let Some(start) = ds.start_time_ns {
                row(ui, "Recorded", format_utc_ns(start));
            }
            row(ui, "Series", ds.series.len().to_string());
            if !ds.groups.is_empty() {
                row(ui, "Groups", ds.groups.len().to_string());
            }
            row(ui, "Time bases", ds.time_bases.len().to_string());
            let unclear = ds.time_bases.iter().filter(|t| t.confidence.needs_attention()).count();
            if unclear > 0 {
                row(
                    ui,
                    "Unclear times",
                    RichText::new(format!("{unclear} {}", chrome::WARN))
                        .color(chrome::warn_colour(ui)),
                );
            }
        }
        if let Some(h) = &f.handle {
            row(ui, "In memory", text::bytes(h.cache_bytes() as u64));
        }
        let state = match &status {
            Status::Opening => "opening…".to_owned(),
            Status::Loading => "reading every series…".to_owned(),
            Status::Ready => "ready".to_owned(),
            Status::Failed(e) => format!("could not be opened: {e}"),
        };
        row(ui, "State", state);
    });
    ui.horizontal(|ui| {
        if ui.button("Close file").clicked() {
            app.act(Action::CloseFile(id));
        }
    });

    let Some(f) = app.file(id) else { return };
    if f.has_can {
        can_section(ui, app, id);
    }
    let Some(f) = app.file(id) else { return };
    if f.format() == Some(crate::files::FileKind::Parquet) {
        parquet_section(ui, app, id);
    }
    let Some(f) = app.file(id) else { return };
    if !f.load_errors.is_empty() {
        let errors = f.load_errors.clone();
        egui::CollapsingHeader::new(format!("Series that could not be read ({})", errors.len()))
            .show(ui, |ui| {
                for e in errors.iter().take(200) {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            });
    }
    if let Some(ds) = &ds {
        if !ds.warnings.is_empty() {
            egui::CollapsingHeader::new(format!("Warnings ({})", ds.warnings.len())).show(
                ui,
                |ui| {
                    for w in ds.warnings.iter().take(500) {
                        ui.label(w);
                    }
                },
            );
        }
        if !ds.metadata.is_empty() {
            egui::CollapsingHeader::new(format!("Metadata ({})", ds.metadata.len()))
                .default_open(true)
                .show(ui, |ui| metadata(ui, ("file meta", id), &ds.metadata));
        }
    }
}

fn can_section(ui: &mut Ui, app: &mut App, id: FileId) {
    let Some(f) = app.file(id) else { return };
    let busy = f.dbc_busy;
    let embedded: Vec<(String, std::sync::Arc<Vec<u8>>)> = f.embedded_dbcs.clone();
    let applied: Vec<String> = f.dbcs.iter().map(|d| d.name.clone()).collect();
    egui::CollapsingHeader::new("CAN bus").default_open(true).show(ui, |ui| {
        ui.label("The file holds raw CAN frames. A DBC file turns them into signals.");
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, egui::Button::new("Load DBC…")).clicked() {
                app.act(Action::DbcDialog(id));
            }
            if busy {
                ui.add(egui::Spinner::new());
                ui.weak("decoding…");
            }
        });
        if !embedded.is_empty() {
            ui.label("DBC files attached to the file:");
            for (name, bytes) in &embedded {
                ui.horizontal(|ui| {
                    ui.monospace(name);
                    let done = applied.contains(name);
                    if ui
                        .add_enabled(
                            !busy && !done,
                            egui::Button::new(if done { "applied" } else { "Apply" }),
                        )
                        .clicked()
                    {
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
            ui.strong(&d.name);
            grid(ui, ("dbc", id, &d.name), |ui| {
                row(ui, "Messages", d.report.messages.to_string());
                row(ui, "Signals", d.report.signals.to_string());
                row(ui, "Frames decoded", d.report.frames_decoded.to_string());
                if d.report.never_present > 0 {
                    row(
                        ui,
                        "Never present",
                        format!("{} signals (multiplexed out)", d.report.never_present),
                    );
                }
            });
            if !d.report.unknown.is_empty() {
                egui::CollapsingHeader::new(format!(
                    "Identifiers the DBC does not know ({})",
                    d.report.unknown.len()
                ))
                .id_salt(("unknown", id, &d.name))
                .show(ui, |ui| {
                    grid(ui, ("unknown grid", id, &d.name), |ui| {
                        for (ident, extended, count) in d.report.unknown.iter().take(100) {
                            let k = if *extended {
                                format!("0x{ident:08X} (ext)")
                            } else {
                                format!("0x{ident:03X}")
                            };
                            row(ui, &k, format!("{count} frames"));
                        }
                    });
                });
            }
        }
    });
}

fn parquet_section(ui: &mut Ui, app: &mut App, id: FileId) {
    let Some(f) = app.file(id) else { return };
    let Some(ds) = f.dataset.clone() else { return };
    let columns: Vec<String> = match ds.metadata.get("columns") {
        Some(MetaValue::List(c)) => {
            c.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
        }
        _ => Vec::new(),
    };
    let detected = ds.metadata.get("layout").map(|v| v.to_string()).unwrap_or_default();
    let key = ui.scope_id().with(("parquet layout", id));
    let mut edit = ui
        .data_mut(|d| d.get_temp::<LayoutEdit>(key))
        .unwrap_or_else(|| initial_layout(f, &columns));
    egui::CollapsingHeader::new("Parquet layout").default_open(false).show(ui, |ui| {
        ui.label(format!("Read as: {detected}"));
        ui.weak(
            "Wide: one column per series, one time column for all. \
             Long: one row per sample, with a column naming the series.",
        );
        ui.horizontal(|ui| {
            ui.radio_value(&mut edit.long, false, "Wide");
            ui.radio_value(&mut edit.long, true, "Long");
        });
        let pick = |ui: &mut Ui, label: &str, value: &mut String, optional: bool| {
            ui.label(label);
            egui::ComboBox::from_id_salt((label, id))
                .selected_text(if value.is_empty() { "—".to_owned() } else { value.clone() })
                .width(180.0)
                .show_ui(ui, |ui| {
                    if optional {
                        ui.selectable_value(value, String::new(), "—");
                    }
                    for c in &columns {
                        ui.selectable_value(value, c.clone(), c);
                    }
                });
            ui.end_row();
        };
        grid(ui, ("parquet grid", id), |ui| {
            if edit.long {
                pick(ui, "Name column", &mut edit.name, false);
                pick(ui, "Time column", &mut edit.time, false);
                pick(ui, "Value column", &mut edit.value, false);
                pick(ui, "Unit column", &mut edit.unit, true);
            } else {
                pick(ui, "Time column", &mut edit.time, true);
            }
        });
        let layout = if edit.long {
            (!edit.name.is_empty() && !edit.time.is_empty() && !edit.value.is_empty()).then(|| {
                tsio::ParquetLayout::Long {
                    name: edit.name.clone(),
                    time: edit.time.clone(),
                    value: edit.value.clone(),
                    unit: (!edit.unit.is_empty()).then(|| edit.unit.clone()),
                }
            })
        } else {
            Some(tsio::ParquetLayout::Wide {
                time: (!edit.time.is_empty()).then(|| edit.time.clone()),
            })
        };
        ui.horizontal(|ui| {
            if ui
                .add_enabled(layout.is_some(), egui::Button::new("Read again"))
                .on_hover_text("Open the file again with this layout; its plots are removed")
                .clicked()
            {
                if let Some(layout) = layout.clone() {
                    app.act(Action::Reopen(id, layout));
                }
            }
            if ui
                .button("Detect")
                .on_hover_text("Open the file again and let the layout be detected")
                .clicked()
            {
                app.act(Action::Reopen(id, tsio::ParquetLayout::Auto));
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(key, edit));
}

fn initial_layout(f: &OpenFile, columns: &[String]) -> LayoutEdit {
    let mut edit = LayoutEdit::default();
    match &f.options.parquet_layout {
        tsio::ParquetLayout::Long { name, time, value, unit } => {
            edit.long = true;
            edit.name = name.clone();
            edit.time = time.clone();
            edit.value = value.clone();
            edit.unit = unit.clone().unwrap_or_default();
        }
        tsio::ParquetLayout::Wide { time } => edit.time = time.clone().unwrap_or_default(),
        tsio::ParquetLayout::Auto => {
            let detected =
                f.dataset.as_ref().and_then(|d| d.metadata.get("layout")).map(|v| v.to_string());
            edit.long = detected.as_deref().is_some_and(|d| d.starts_with("long"));
            // `long: name `n`, time `t`, value `v`, unit `u``: take the names back out.
            if let Some(d) = detected.filter(|_| edit.long) {
                let names: Vec<&str> = d.split('`').skip(1).step_by(2).collect();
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
    heading(ui, &g.name);
    below_heading(ui, ("group", file, gid.0), |ui| group_details(ui, app, &ds, file, gid));
}

fn group_details(ui: &mut Ui, app: &mut App, ds: &Dataset, file: FileId, gid: GroupId) {
    let Some(g) = ds.group(gid) else { return };
    let members: Vec<SeriesKey> = ds
        .series
        .iter()
        .filter(|s| s.group == Some(gid) && s.dtype.is_plottable() && !s.is_master)
        .map(|s| SeriesKey { file, series: s.id })
        .collect();
    grid(ui, ("group", file, gid.0), |ui| {
        let path = group_path(ds, g.parent);
        if !path.is_empty() {
            row(ui, "In", path);
        }
        row(ui, "Kind", format!("{:?}", g.kind).to_lowercase());
        row(ui, "Series", ds.series.iter().filter(|s| s.group == Some(gid)).count().to_string());
        if let Some(c) = &g.comment {
            row(ui, "Comment", c.as_str());
        }
    });
    if !members.is_empty() {
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(format!("Plot all {} as a group", members.len()))
                .on_hover_text(
                    "One plot of all its plottable series, each against a y axis of its own",
                )
                .clicked()
            {
                app.act(Action::PlotGroup(members.clone(), GroupMode::Shared));
            }
            if ui.button("Plot each").on_hover_text("A plot for every plottable series").clicked() {
                for k in &members {
                    app.act(Action::Plot(*k));
                }
            }
        });
    }
    if !g.metadata.is_empty() {
        egui::CollapsingHeader::new(format!("Metadata ({})", g.metadata.len()))
            .default_open(true)
            .show(ui, |ui| metadata(ui, ("group meta", file, gid.0), &g.metadata));
    }
}
