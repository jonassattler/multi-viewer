//! The chrome of the channel browser: file bar, search tools, list or tree, tabs, dimensions
//! and filter chips.

use egui::{Color32, Rect, Sense, Ui, Vec2};

use crate::app::App;
use crate::carbon::{self, Hint, Icon, Size};
use crate::channels::{Dimension, FilterChipKind, Layout};
use crate::files::FileId;
use crate::names::Name;
use crate::tr;

use super::{MARGIN, ROW_H};

/// Height of the controls under the search: none of them is taller than that field.
const CTRL_H: f32 = 24.0;

/// Compact rows of the open files, above the search.
pub fn file_bar(ui: &mut Ui, app: &mut App) {
    if app.files.is_empty() {
        return;
    }
    let files: Vec<(FileId, usize)> = app
        .files
        .iter()
        .map(|file| {
            let total = file.dataset.as_ref().map_or(0, |d| d.series.len());
            (file.id, total)
        })
        .collect();
    let most = (files.len() as f32 * ROW_H).min(ROW_H * 4.0);
    egui::ScrollArea::vertical().max_height(most).id_salt("file bar").show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (id, total) in files {
            let size = Vec2::new(ui.available_width(), ROW_H);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let response = ui.interact(rect, ui.scope_id().with(("file bar", id)), Sense::click());
            super::file_row_as(ui, app, rect, (&response, false), id, total, total, true, true);
        }
    });
    ui.add_space(4.0);
}

/// The exclusive channel / file / unit switches, at the right of the search field.
pub fn search_tools(ui: &mut Ui, app: &mut App, head: Rect) {
    let t = carbon::of(ui);
    let side = super::SEARCH_ICON;
    let gap = 2.0;
    let y = head.center().y - side / 2.0;
    let right = head.right() - MARGIN;
    let at = |i: f32| {
        Rect::from_min_size(egui::pos2(right - side - i * (side + gap), y), Vec2::splat(side))
    };
    let spots = [at(0.0), at(1.0), at(2.0)];
    let group = Rect::from_min_max(
        egui::pos2(spots[2].left() - 2.0, y - 2.0),
        egui::pos2(spots[0].right() + 2.0, y + side + 2.0),
    );
    ui.painter().rect_filled(group, 2.0, t.layer_01);
    let draw = |ui: &mut Ui, rect: Rect, id: &str, icon: Icon, on: bool, hint: &str| {
        let id = ui.scope_id().with(("search tool", id));
        let response = ui.interact(rect, id, Sense::click()).hint(hint);
        let fill = if on {
            t.layer_selected_inverse
        } else if response.hovered() {
            t.background_hover
        } else {
            t.field_02
        };
        let ink = if on { t.text_inverse } else { t.text_primary };
        ui.painter().rect_filled(rect, 0.0, fill);
        carbon::paint_icon(ui.painter(), rect.shrink(2.0), icon, ink);
        response
    };
    let unit = app.tree.view.search.unit;
    let file = app.tree.view.search.file;
    let channel = app.tree.view.search.channel;
    if draw(ui, spots[0], "D", Icon::SearchFolder, file, tr!("tree-search-file")).clicked() {
        if file {
            app.tree.view.clear_search_dimension();
        } else {
            app.tree.view.set_search_dimension(Dimension::File);
        }
    }
    if draw(ui, spots[1], "U", Icon::SearchUnit, unit, tr!("tree-search-unit")).clicked() {
        if unit {
            app.tree.view.clear_search_dimension();
        } else {
            app.tree.view.set_search_dimension(Dimension::Unit);
        }
    }
    if draw(ui, spots[2], "K", Icon::SearchChannel, channel, tr!("tree-search-channel")).clicked() {
        if channel {
            app.tree.view.clear_search_dimension();
        } else {
            app.tree.view.set_search_dimension(Dimension::Channel);
        }
    }
}

/// List or tree, and which dimension the tabs are of.
pub fn layout_row(ui: &mut Ui, app: &mut App) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        layout_button(ui, app, Layout::List, tr!("tree-layout-list"));
        layout_button(ui, app, Layout::Tree, tr!("tree-layout-tree"));
        ui.add_space(4.0);
        // A list has nothing to close.
        let folds = app.tree.view.layout == Layout::Tree;
        let collapse = ui
            .add_enabled_ui(folds, |ui| carbon::icon_button(ui, Icon::CollapseAll, CTRL_H))
            .inner
            .hint(tr!("tree-collapse-all"));
        app.tree.drawn.collapse_all = Some(collapse.rect);
        if folds && collapse.clicked() {
            super::collapse_all(app);
        }
        ui.add_space(4.0);
        let value = match app.tree.view.tab_dimension {
            None => tr!("tree-tabs-none"),
            Some(d) => dim_label(d),
        };
        let wide = ui.available_width().max(0.0);
        carbon::Dropdown::new("tab dimension", titled(tr!("tree-tabs"), &value))
            .width(wide)
            .height(CTRL_H)
            .show(ui, |ui| {
                if carbon::option(ui, &mut app.tree.view.tab_dimension, None, tr!("tree-tabs-none"))
                    .clicked()
                {
                    app.tree.view.tab_selection.clear();
                }
                for d in Dimension::ALL {
                    if carbon::option(ui, &mut app.tree.view.tab_dimension, Some(d), dim_label(d))
                        .clicked()
                    {
                        app.tree.view.tab_selection.clear();
                    }
                }
            });
    });
}

fn layout_button(ui: &mut Ui, app: &mut App, layout: Layout, text: &str) {
    let on = app.tree.view.layout == layout;
    let button = if on { carbon::Button::secondary(text) } else { carbon::Button::ghost(text) };
    if ui.add(button.size(Size::Xs)).clicked() && !on {
        app.tree.view.layout = layout;
    }
}

/// Group, colour and sort, each a cascade of dimensions.
pub fn dim_picks(ui: &mut Ui, app: &mut App) {
    two_cols(
        ui,
        |ui| {
            pick(ui, "group dimension", tr!("tree-group"), &mut app.tree.view.group_by);
        },
        |ui| {
            pick(ui, "colour dimension", tr!("tree-colour"), &mut app.tree.view.color_by);
        },
    );
    two_cols(
        ui,
        |ui| {
            pick_sort(ui, &mut app.tree.view.sort_by, &mut app.tree.view.sort_desc);
        },
        |ui| {
            let old_file = app.tree.filters.file.is_some() || app.tree.filters.group.is_some();
            if old_file {
                if ui
                    .add(
                        carbon::Button::ghost(tr!("tree-all-files"))
                            .size(Size::Xs)
                            .width(ui.available_width()),
                    )
                    .clicked()
                {
                    app.tree.filters.file = None;
                    app.tree.filters.group = None;
                }
            }
        },
    );
    if !app.tree.view.filter.is_empty()
        && ui
            .add(
                carbon::Button::ghost(tr!("tree-filter-reset"))
                    .size(Size::Xs)
                    .width(ui.available_width()),
            )
            .clicked()
    {
        app.tree.view.filter.clear();
    }
}

fn two_cols(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    let gap = 4.0;
    let wide = ((ui.available_width() - gap) / 2.0).max(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(
            Vec2::new(wide, CTRL_H),
            egui::Layout::left_to_right(egui::Align::Center),
            left,
        );
        ui.add_space(gap);
        ui.allocate_ui_with_layout(
            Vec2::new(wide, CTRL_H),
            egui::Layout::left_to_right(egui::Align::Center),
            right,
        );
    });
}

fn titled(title: &str, value: &str) -> egui::WidgetText {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        title,
        0.0,
        egui::TextFormat {
            font_id: carbon::semibold(carbon::BODY),
            color: Color32::PLACEHOLDER,
            ..Default::default()
        },
    );
    job.append(
        &format!(": {value}"),
        0.0,
        egui::TextFormat {
            font_id: carbon::sans(carbon::BODY),
            color: Color32::PLACEHOLDER,
            ..Default::default()
        },
    );
    job.into()
}

fn pick(ui: &mut Ui, id: &str, label: &str, path: &mut Vec<Dimension>) {
    let value = if path.is_empty() {
        tr!("tree-tabs-none").to_owned()
    } else {
        path.iter().map(|d| dim_label(*d)).collect::<Vec<_>>().join(" / ")
    };
    let wide = ui.available_width().max(0.0);
    let open_id = ui.scope_id().with((id, "cascade"));
    let mut drew = false;
    carbon::Dropdown::new(id, titled(label, &value))
        .width(wide)
        .height(CTRL_H)
        .several()
        .list(Vec2::new(wide.max(176.0), 280.0))
        .show(ui, |ui| {
            drew = true;
            let mut open_path: Vec<Dimension> =
                ui.data(|d| d.get_temp(open_id)).unwrap_or_default();
            if cascade_row(ui, tr!("tree-tabs-none"), 0, path.is_empty(), false, false).0 {
                path.clear();
                open_path.clear();
                ui.close();
            }
            cascade_level(ui, path, &mut open_path, &[], 0);
            ui.data_mut(|d| d.insert_temp(open_id, open_path));
        });
    if !drew {
        ui.data_mut(|d| d.remove_temp::<Vec<Dimension>>(open_id));
    }
}

/// Sort by the same cascade, then ascending or descending under a line.
fn pick_sort(ui: &mut Ui, path: &mut Vec<Dimension>, descending: &mut bool) {
    let value = if path.is_empty() {
        tr!("tree-tabs-none").to_owned()
    } else {
        path.iter().map(|d| dim_label(*d)).collect::<Vec<_>>().join(" / ")
    };
    let wide = ui.available_width().max(0.0);
    let open_id = ui.scope_id().with(("sort dimension", "cascade"));
    let mut drew = false;
    carbon::Dropdown::new("sort dimension", titled(tr!("tree-sort-by"), &value))
        .width(wide)
        .height(CTRL_H)
        .several()
        .list(Vec2::new(wide.max(176.0), 320.0))
        .show(ui, |ui| {
            drew = true;
            let mut open_path: Vec<Dimension> =
                ui.data(|d| d.get_temp(open_id)).unwrap_or_default();
            if cascade_row(ui, tr!("tree-tabs-none"), 0, path.is_empty(), false, false).0 {
                path.clear();
                open_path.clear();
                ui.close();
            }
            cascade_level(ui, path, &mut open_path, &[], 0);
            sort_divider(ui);
            if cascade_row(ui, tr!("tree-sort-asc"), 0, !*descending, false, false).0 {
                *descending = false;
            }
            if cascade_row(ui, tr!("tree-sort-desc"), 0, *descending, false, false).0 {
                *descending = true;
            }
            ui.data_mut(|d| d.insert_temp(open_id, open_path));
        });
    if !drew {
        ui.data_mut(|d| d.remove_temp::<Vec<Dimension>>(open_id));
    }
}

fn sort_divider(ui: &mut Ui) {
    let height = 9.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let stroke = egui::Stroke::new(1.0, carbon::of(ui).border_subtle_01);
    ui.painter().hline(rect.x_range(), rect.center().y, stroke);
}

fn cascade_level(
    ui: &mut Ui,
    path: &mut Vec<Dimension>,
    open_path: &mut Vec<Dimension>,
    prefix: &[Dimension],
    depth: usize,
) {
    for dimension in crate::channels::ViewSpec::remaining(prefix) {
        let mut next = prefix.to_vec();
        next.push(dimension);
        let can_more = !crate::channels::ViewSpec::remaining(&next).is_empty();
        let expanded = open_path.starts_with(&next);
        let selected = path.as_slice() == next.as_slice();
        let (picked, more) =
            cascade_row(ui, dim_label(dimension), depth, selected, can_more, expanded);
        if picked {
            *path = next;
            open_path.clear();
            ui.close();
            return;
        }
        if more {
            *open_path = next.clone();
        }
        if (expanded || more) && can_more {
            cascade_level(ui, path, open_path, &next, depth + 1);
        }
    }
}

/// One entry of a cascade: the name applies that path, the arrow opens what is still unused.
fn cascade_row(
    ui: &mut Ui,
    text: &str,
    depth: usize,
    selected: bool,
    can_more: bool,
    expanded: bool,
) -> (bool, bool) {
    let t = carbon::of(ui);
    let height = ui.spacing().interact_size.y;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let more = Rect::from_min_max(egui::pos2(rect.right() - 24.0, rect.top()), rect.right_bottom());
    let name = if can_more {
        Rect::from_min_max(rect.min, egui::pos2(more.left(), rect.bottom()))
    } else {
        rect
    };
    let id = ui.scope_id().with(("cascade", depth, text, can_more));
    let name_response = ui.interact(name, id.with("name"), Sense::click());
    let more_response = can_more.then(|| ui.interact(more, id.with("more"), Sense::click()));
    if ui.is_rect_visible(rect) {
        let hot = name_response.hovered() || more_response.as_ref().is_some_and(|r| r.hovered());
        let fill = match (selected, hot) {
            (true, true) => t.layer_selected_hover_01,
            (true, false) => t.layer_selected_01,
            (false, true) => t.layer_hover_01,
            (false, false) => egui::Color32::TRANSPARENT,
        };
        ui.painter().rect_filled(rect, 0.0, fill);
        let ink = if selected || hot { t.text_primary } else { t.text_secondary };
        ui.painter().text(
            egui::pos2(rect.left() + 8.0 + depth as f32 * 12.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            text,
            carbon::sans(carbon::LABEL),
            ink,
        );
        if can_more {
            let turn = if expanded { 0.0 } else { -std::f32::consts::FRAC_PI_2 };
            carbon::paint_caret(ui.painter(), more.center(), turn, t.icon_primary);
        }
    }
    (name_response.clicked(), more_response.is_some_and(|r| r.clicked()))
}

/// Tabs of the chosen dimension, wrapping, at most five rows.
pub fn tabs(ui: &mut Ui, app: &mut App) {
    if app.tree.view.tab_dimension.is_none() || app.tree.tabs.is_empty() {
        return;
    }
    let tabs = app.tree.tabs.clone();
    let selected = app.tree.view.tab_selection.clone();
    let most = 5.0 * CTRL_H;
    egui::ScrollArea::vertical().max_height(most).id_salt("channel tabs").show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if tag(ui, tr!("tree-tabs-all"), selected.is_empty()) {
                app.tree.view.click_tab("", false);
            }
            for value in tabs {
                let on = selected.iter().any(|v| v == &value);
                if tag(ui, &value, on) {
                    let toggle = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
                    app.tree.view.click_tab(&value, toggle);
                }
            }
        });
    });
}

/// Filter chips; a click takes that filter off.
pub fn chips(ui: &mut Ui, app: &mut App) {
    let chips = app.tree.view.filter.chips();
    if chips.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for chip in chips {
            let text = chip_text(&chip.kind);
            if tag(ui, &text, true) {
                app.tree.view.filter.remove_chip_kind(&chip.kind);
            }
        }
    });
}

/// A compact tag: a click is the whole of it, with no × of its own.
fn tag(ui: &mut Ui, text: &str, on: bool) -> bool {
    let t = carbon::of(ui);
    let look = if on { t.tag_blue } else { t.tag_gray };
    let font = carbon::sans(carbon::LABEL);
    let name = Name::plain(text);
    let room = ui.available_width().max(24.0);
    let fitted = name.fitted(ui.ctx(), &font, (room - 16.0).max(8.0));
    let galley = ui.fonts_mut(|f| f.layout_job(fitted.job(&font, look.text)));
    let wide = (galley.size().x + 16.0).min(room).ceil();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(wide, CTRL_H), Sense::click());
    let fill = if response.hovered() { look.hover } else { look.background };
    carbon::paint_tag(ui.painter(), rect, fill);
    ui.painter().galley(
        egui::pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
        galley,
        look.text,
    );
    response.clicked()
}

pub(crate) fn chip_text(kind: &FilterChipKind) -> String {
    match kind {
        FilterChipKind::Dimension { dimension, value, hide: true } => {
            format!("{} ≠ {value}", dim_label(*dimension))
        }
        FilterChipKind::Dimension { dimension, value, hide: false } => {
            format!("{} = {value}", dim_label(*dimension))
        }
        FilterChipKind::Channels { exclusive: true, count } => {
            tr!("tree-filter-exclusive", count = *count).to_owned()
        }
        FilterChipKind::Channels { exclusive: false, count } => {
            tr!("tree-filter-hidden", count = *count).to_owned()
        }
    }
}

pub fn dim_label(dimension: Dimension) -> &'static str {
    match dimension {
        Dimension::File => tr!("tree-dim-file"),
        Dimension::Channel => tr!("tree-dim-channel"),
        Dimension::Unit => tr!("tree-dim-unit"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::Dimension;

    #[test]
    fn chip_text_has_no_dismiss_mark() {
        let text = chip_text(&FilterChipKind::Dimension {
            dimension: Dimension::Unit,
            value: "N".to_owned(),
            hide: false,
        });
        assert!(text.contains('N'));
        assert!(!text.contains('×'));
        let hidden = chip_text(&FilterChipKind::Channels { exclusive: false, count: 2 });
        assert!(!hidden.contains('×'));
    }
}
