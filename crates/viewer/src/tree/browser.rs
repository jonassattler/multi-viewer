//! What is over the list of channels: the files that are open, what the search looks at, and below it
//! what the channels are arranged by ([`arrange`]) and which of them are left out.

use egui::{pos2, vec2, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::app::App;
use crate::carbon::{self, Hint, Icon};
use crate::channels::{By, Dimension, FilterChipKind};
use crate::files::FileId;
use crate::names::Name;
use crate::tr;

use super::arrange::{self, Which, FIELD_H, PILL_H};
use super::{MARGIN, ROW_H};

/// How many of the open files are in sight at once, and how many rows of tags.
const FILES_IN_SIGHT: f32 = 4.0;
const TAGS_IN_SIGHT: f32 = 5.0;
/// More values than these nobody looks through: the search finds the others.
const MOST_TAGS: usize = 500;
/// Between what is arranged below one another, and between two tags.
const GAP: f32 = 8.0;

/// The files that are open, over the search: on a ground of their own, which is as wide as the panel,
/// with what they are over them, which folds them away, and a line under them.
pub fn open_files(ui: &mut Ui, app: &mut App) {
    if app.files.is_empty() || !app.settings.left_panel.open_files {
        return;
    }
    let t = carbon::of(ui);
    let files: Vec<(FileId, usize)> = app
        .files
        .iter()
        .map(|file| (file.id, file.dataset.as_ref().map_or(0, |ds| ds.series.len())))
        .collect();
    let folded = app.tree.files_folded;
    let most = if folded { 0.0 } else { (files.len() as f32).min(FILES_IN_SIGHT) * ROW_H };
    let top = ui.cursor().top();
    let below = if folded { 0.0 } else { most + GAP };
    let size = vec2(ui.available_width(), FIELD_H + below);
    let all = Rect::from_min_size(pos2(ui.max_rect().left(), top), size);
    let ground = all.expand2(vec2(MARGIN, 0.0));
    ui.painter().rect_filled(ground, 0.0, t.layer_01);
    let head = ui.interact(
        ground.with_max_y(top + FIELD_H),
        ui.scope_id().with("open files head"),
        Sense::click(),
    );
    if head.clicked() {
        app.tree.files_folded = !folded;
        ui.ctx().request_repaint();
    }
    head.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, !folded, tr!("tree-open"))
    });
    if head.hovered() {
        ui.painter().rect_filled(head.rect, 0.0, t.layer_hover_01);
    }
    let line = Stroke::new(1.0, t.border_subtle_01);
    ui.painter().hline(ground.x_range(), ground.bottom() - 0.5, line);
    app.tree.drawn.open_files = Some(ground);
    app.tree.drawn.open_files_head = Some(head.rect);
    if head.has_focus() {
        carbon::focus_ring(ui.painter(), t, head.rect, false);
    }

    let (head, rows) = all.split_top_bottom_at_y(all.top() + FIELD_H);
    let font = carbon::semibold(carbon::BODY);
    let title = ui.painter().layout_no_wrap(tr!("tree-open").to_owned(), font, t.text_primary);
    carbon::paint_centred(ui.painter(), head.left(), head.center().y, title, 0.0, t.text_primary);
    let chevron = pos2(head.right() - 8.0, head.center().y);
    let turned = if folded { 0.0 } else { std::f32::consts::PI };
    carbon::paint_chevron(ui.painter(), chevron, turned, t.icon_primary);
    if folded {
        // How many there are, for none to be forgotten.
        let font = carbon::mono(carbon::LABEL);
        let count = ui.painter().layout_no_wrap(files.len().to_string(), font, t.text_secondary);
        let left = chevron.x - 16.0 - count.size().x;
        carbon::paint_centred(ui.painter(), left, head.center().y, count, 0.0, t.text_secondary);
    } else {
        let rows = rows.with_max_y(rows.bottom() - GAP);
        let ui_of_rows =
            &mut ui.new_child(egui::UiBuilder::new().max_rect(rows).id_salt("open files"));
        carbon::on_layer(ui_of_rows);
        let area = egui::ScrollArea::vertical().max_height(most).auto_shrink(false);
        ui_of_rows.spacing_mut().item_spacing.y = 0.0;
        area.show_rows(ui_of_rows, ROW_H, files.len(), |ui, sight| {
            for &(id, total) in &files[sight] {
                let size = Vec2::new(ui.available_width(), ROW_H);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let id_of_row = ui.scope_id().with(("open file", id));
                let response = ui.interact(rect, id_of_row, Sense::click());
                super::file_row_as(ui, app, rect, (&response, false), id, total, total, true, true);
            }
        });
    }
    let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.y, 0.0);
    ui.advance_cursor_after_rect(all);
    ui.add_space(GAP);
    ui.spacing_mut().item_spacing.y = gap;
}

/// How much of the search's row, which is so wide, the buttons in it take. In a narrow panel they are
/// no wider than the text needs them to be.
pub fn scopes_width(app: &App, room: f32) -> f32 {
    const FOR_TEXT: f32 = 104.0;
    let n = Dimension::there(app.tree.view.has_groups).len() as f32;
    (room - FOR_TEXT).clamp(n * 24.0, n * carbon::HEAD_H).floor()
}

/// What the search looks at, in the last part of its row: one of them, or with none on all of them.
pub fn scopes(ui: &mut Ui, app: &mut App, all: Rect) {
    let t = carbon::of(ui);
    let (there, scope) = (Dimension::there(app.tree.view.has_groups), app.tree.view.scope());
    let size = vec2(all.width() / there.len() as f32, all.height());
    for (i, dimension) in there.into_iter().enumerate() {
        let min = pos2(all.left() + i as f32 * size.x, all.top());
        let rect = Rect::from_min_size(min, size);
        let on = scope == Some(dimension);
        let (name, hint) = match dimension {
            Dimension::File => (tr!("tree-search-files"), tr!("tree-search-files.hint")),
            Dimension::Group => (tr!("tree-search-groups"), tr!("tree-search-groups.hint")),
            Dimension::Unit => (tr!("tree-search-units"), tr!("tree-search-units.hint")),
            Dimension::Channel => (tr!("tree-search-channels"), tr!("tree-search-channels.hint")),
        };
        let look = (arrange::icon(dimension), arrange::tag(dimension, t));
        let id = ui.scope_id().with(("search in", dimension));
        let button = carbon::hued_button_at(ui, rect, id, look, on, name);
        app.tree.drawn.scopes.push((dimension, rect));
        if button.clicked() {
            app.tree.view.search = Some(dimension).filter(|_| !on);
            ui.ctx().request_repaint();
        }
        button.hint(format!("{name}\n{hint}"));
    }
    // The line of the field goes on under them.
    carbon::underline(ui, all);
}

/// The row under the search: what the channels are sorted by, of what there are tabs, and the button
/// that closes all groups, or opens them. Below it what these two need besides.
pub fn arranges(ui: &mut Ui, app: &mut App) {
    const APART: f32 = 4.0;
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let (was, groups) = (app.tree.view.by, app.tree.view.has_groups);
    let (by, drawn) = (&mut app.tree.view.by, &mut app.tree.drawn.arrange);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), FIELD_H), Sense::hover());
    let fold = row.with_min_x(row.right() - FIELD_H);
    let [sort, tabs] = arrange::fields(ui, fold.left() - row.left() - 2.0 * APART, groups);
    let of_row = egui::UiBuilder::new().max_rect(row).id_salt("arranges");
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let ui_of_row = &mut ui.new_child(of_row.layout(layout));
    arrange::sort(ui_of_row, by, groups, sort, drawn);
    ui_of_row.add_space(APART);
    arrange::tabs(ui_of_row, by, groups, tabs, drawn);
    fold_all(ui_of_row, app, fold);

    if app.tree.view.by.sort == By::Custom {
        ui.add_space(GAP);
        let (by, drawn) = (&mut app.tree.view.by, &mut app.tree.drawn.arrange);
        arrange::levels(ui, Which::Sort, &mut by.sort_custom, groups, drawn);
    }
    if app.tree.view.by.tabs != was.tabs {
        // Those are values of something else.
        app.tree.view.tab_selection.clear();
        app.tree.tabs.clear();
        ui.ctx().request_repaint();
    }
    values(ui, app);
    // What is next has a ground under the pointer, which is not to touch any of this.
    ui.add_space(GAP);
}

/// The button that closes all groups, and once all are closed opens them.
fn fold_all(ui: &mut Ui, app: &mut App, rect: Rect) {
    let open = app.tree.any_open();
    let (icon, name) = match open {
        Some(false) => (Icon::ExpandAll, tr!("tree-expand-all")),
        Some(true) | None => (Icon::CollapseAll, tr!("tree-collapse-all")),
    };
    let id = ui.scope_id().with("fold all");
    let button =
        ui.add_enabled_ui(open.is_some(), |ui| carbon::icon_button_at(ui, rect, id, icon)).inner;
    app.tree.drawn.fold_all = Some((rect, open));
    if button.clicked() {
        match open {
            Some(true) => super::collapse_all(app),
            Some(false) => super::expand_all(app),
            None => {}
        }
        ui.ctx().request_repaint();
    }
    button.hint(name).hint_disabled(tr!("tree-collapse-all.disabled"));
}

/// The values of what there are tabs of, as tags: one of them is listed alone, and with Ctrl several.
/// They are as wide as the panel, whatever they are, and scrolled where they are many.
fn values(ui: &mut Ui, app: &mut App) {
    let tabs = app.tree.view.arranged().tabs;
    let Some(dimension) = tabs.filter(|_| !app.tree.tabs.is_empty()) else {
        return;
    };
    let t = carbon::of(ui);
    let (tag, font) = (arrange::tag(dimension, t), carbon::sans(carbon::LABEL));
    const PAD: f32 = 8.0;
    ui.add_space(GAP);
    // Where each is, before any is drawn: there can be hundreds, and few of them are in sight.
    let bar = ui.spacing().scroll.allocated_width();
    let room = (ui.available_width() - bar).max(3.0 * PILL_H);
    let every = tr!("tree-tabs-all");
    let values = &app.tree.tabs[..app.tree.tabs.len().min(MOST_TAGS)];
    let left_out = app.tree.tabs.len() - values.len();
    let mut at = Vec2::ZERO;
    let mut place = |text: &str| {
        let wide = |f: &mut egui::epaint::FontsView<'_>| -> f32 {
            text.chars().map(|c| f.glyph_width(&font, c)).sum()
        };
        let wide = (ui.fonts_mut(wide).ceil() + 2.0 * PAD + 2.0).min(room);
        if at.x > 0.0 && at.x + wide > room {
            at = vec2(0.0, at.y + PILL_H + GAP / 2.0);
        }
        let place = Rect::from_min_size(at.to_pos2(), vec2(wide, PILL_H));
        at.x += wide + GAP / 2.0;
        place
    };
    let mut places = vec![(None, place(every))];
    places.extend(values.iter().map(|value| (Some(value.as_str()), place(value))));
    let tall = at.y + PILL_H;
    let most = TAGS_IN_SIGHT * (PILL_H + GAP / 2.0);
    let area = egui::ScrollArea::vertical().max_height(most).auto_shrink([false, true]);
    let mut clicked = None;
    let selected = &app.tree.view.tab_selection;
    let drawn = &mut app.tree.drawn.values;
    let shown = area.id_salt(("tree values", dimension)).show_viewport(ui, |ui, sight| {
        let note = if left_out > 0 { PILL_H } else { 0.0 };
        let (all, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), tall + note), Sense::hover());
        let in_sight = |place: &Rect| place.max.y >= sight.min.y && place.min.y <= sight.max.y;
        for (value, place) in places.into_iter().filter(|(_, place)| in_sight(place)) {
            let rect = place.translate(all.min.to_vec2());
            let on = match value {
                None => selected.is_empty(),
                Some(value) => selected.iter().any(|is| is == value),
            };
            let id = ui.scope_id().with(("value", value));
            let response = ui.interact(rect, id, Sense::click());
            let (fill, ink) = match (on, response.hovered()) {
                (true, false) => (tag.background, tag.text),
                (true, true) => (tag.hover, tag.text),
                (false, false) => (egui::Color32::TRANSPARENT, t.text_primary),
                (false, true) => (t.background_hover, t.text_primary),
            };
            let text = value.unwrap_or(every);
            let p = ui.painter();
            carbon::paint_tag(p, rect, fill);
            let round = CornerRadius::same((PILL_H / 2.0) as u8);
            if response.has_focus() {
                p.rect_stroke(rect, round, Stroke::new(2.0, t.focus), StrokeKind::Inside);
            } else if !on {
                let edge = Stroke::new(1.0, t.border_strong_01);
                p.rect_stroke(rect, round, edge, StrokeKind::Inside);
            }
            let fits = super::fitted(ui, text, &font, rect.width() - 2.0 * PAD);
            let cut = fits != text;
            let galley = p.layout_no_wrap(fits, font.clone(), ink);
            let left = rect.center().x - galley.size().x / 2.0;
            carbon::paint_centred(p, left, rect.center().y, galley, 0.0, ink);
            drawn.push((value.map(str::to_owned), rect));
            if response.clicked() {
                clicked = Some(value.map(str::to_owned));
            }
            response
                .widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, text));
            if cut {
                response.hint(text);
            } else if value.is_some() {
                response.hint(tr!("tree-tabs-several"));
            }
        }
        if left_out > 0 {
            let at = pos2(all.left(), all.bottom() - PILL_H / 2.0);
            let more = tr!("tree-tabs-more", n = left_out);
            let more = ui.painter().layout_no_wrap(more, font.clone(), t.text_helper);
            carbon::paint_centred(ui.painter(), at.x, at.y, more, 0.0, t.text_helper);
        }
    });
    app.tree.drawn.values_in = Some(shown.inner_rect);
    if let Some(value) = clicked {
        let several = ui.input(|i| i.modifiers.command);
        match value {
            None => app.tree.view.tab_selection.clear(),
            Some(value) => app.tree.view.click_tab(&value, several),
        }
        ui.ctx().request_repaint();
    }
}

/// The tabs the channels are listed by, and under the last of them what the user puts together there.
pub fn views(ui: &mut Ui, app: &mut App) {
    let (was, groups) = (app.tree.view.by, app.tree.view.has_groups);
    let (by, drawn) = (&mut app.tree.view.by, &mut app.tree.drawn.arrange);
    arrange::views(ui, by, groups, drawn);
    if by.view == By::Custom {
        ui.add_space(GAP);
        arrange::levels(ui, Which::View, &mut by.view_custom, groups, drawn);
    }
    if app.tree.view.by != was {
        ui.ctx().request_repaint();
    }
    ui.add_space(GAP);
}

/// What is left out of the list or shown alone: a tag for each, whose × takes it off, and what takes
/// all of them off.
pub fn chips(ui: &mut Ui, app: &mut App) {
    let chips = app.tree.view.filter.chips();
    if chips.is_empty() {
        return;
    }
    let t = carbon::of(ui);
    let most = TAGS_IN_SIGHT * (PILL_H + GAP / 2.0);
    let area = egui::ScrollArea::vertical().max_height(most).auto_shrink([false, true]);
    area.id_salt("tree chips").show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(GAP / 2.0);
            let room = ui.max_rect().width();
            for chip in chips {
                let dimension = match chip {
                    FilterChipKind::Dimension { dimension, .. } => dimension,
                    FilterChipKind::Channels { .. } => Dimension::Channel,
                };
                let (look, says) = (arrange::tag(dimension, t), Name::plain(chip_text(&chip)));
                let id = ui.scope_id().with(("chip", &chip));
                let hints = [says.text().to_owned(), tr!("tree-only-take-off").to_owned()];
                let hints = [hints[0].as_str(), hints[1].as_str()];
                let (close, off) = carbon::dismissible_tag(ui, id, look, &says, room, hints);
                if off {
                    app.tree.view.filter.remove_chip(&chip);
                    ui.ctx().request_repaint();
                }
                app.tree.drawn.chips.push((chip, close));
            }
            let reset = carbon::Button::ghost(tr!("tree-filter-reset")).size(carbon::Size::Xs);
            if ui.add(reset).clicked() {
                app.tree.view.filter.clear();
                ui.ctx().request_repaint();
            }
        });
    });
    ui.add_space(GAP);
}

pub(crate) fn chip_text(kind: &FilterChipKind) -> String {
    match kind {
        FilterChipKind::Dimension { dimension, value, hide } => {
            format!("{} {} {value}", dim_label(*dimension), if *hide { "≠" } else { "=" })
        }
        FilterChipKind::Channels { exclusive: true, count } => {
            tr!("tree-filter-only", count = *count)
        }
        FilterChipKind::Channels { exclusive: false, count } => {
            tr!("tree-filter-hidden", count = *count)
        }
    }
}

/// What one of a dimension is called.
pub fn dim_label(dimension: Dimension) -> &'static str {
    match dimension {
        Dimension::File => tr!("tree-dim-file"),
        Dimension::Group => tr!("tree-dim-group"),
        Dimension::Channel => tr!("tree-dim-channel"),
        Dimension::Unit => tr!("tree-dim-unit"),
    }
}
