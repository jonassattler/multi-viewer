//! What is around the three panels: the header at the top -- Carbon's UI shell header, Gray
//! 100 in either theme -- the status line at the bottom, and the badges that tell file
//! formats apart.

use egui::{Align2, CornerRadius, Rect, RichText, Sense, Ui, Vec2};

use crate::app::{Action, App};
use crate::carbon::{self, Checkbox, Icon, Severity, Tag, Tokens};
use crate::files::{FileKind, Status};
use crate::settings::{LineMode, Theme};
use crate::text;
use crate::units;

/// The header: the product's name, Open… and Options at the left, the theme at the right.
pub fn top_bar(ui: &mut Ui, app: &mut App) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    ui.horizontal(|ui| {
        carbon::header_name(ui, "multi-viewer");
        if carbon::header_item(ui, "Open…", false)
            .on_hover_text("Open MDF, RPC III or Parquet files (Ctrl+O)")
            .clicked()
        {
            app.act(Action::OpenDialog);
        }
        options_menu(ui, app);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            theme_button(ui, app);
        });
    });
}

/// One button for the theme: a click moves on from system to light to dark and back.
fn theme_button(ui: &mut Ui, app: &mut App) {
    let theme = app.settings.theme;
    let next = theme.next();
    let response = carbon::header_action(ui, theme.icon(), &format!("Theme: {}", theme.label()))
        .on_hover_text(format!("Theme: {}. Click for {}.", theme.label(), next.label()));
    if response.clicked() {
        let mut s = app.settings.clone();
        s.theme = next;
        app.set_settings(s);
    }
}

/// A heading inside a menu: `label-01`, secondary.
fn menu_heading(ui: &mut Ui, text: &str) {
    ui.add_space(2.0);
    carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, text)));
}

fn options_menu(ui: &mut Ui, app: &mut App) {
    let mut s = app.settings.clone();
    let starts = app
        .files
        .iter()
        .filter(|f| f.dataset.as_ref().is_some_and(|d| d.start_time_ns.is_some()))
        .count();
    let can = app.files.iter().filter(|f| f.has_can).count();
    let mut load_dbc = false;
    let mut open_units = false;
    let dark = app.dark;
    let align = &mut app.pane.align_starts;
    let response = carbon::header_item(ui, "Options", true);
    // Where this menu's own widgets were drawn: the self-test clicks by these.
    let mut last = Last { options: Some(response.rect), ..Default::default() };
    egui::Popup::menu(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(260.0);
            ui.spacing_mut().button_padding = egui::vec2(12.0, 4.0);
            menu_heading(ui, "Theme");
            carbon::in_menu(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    for t in Theme::ALL {
                        carbon::radio_value(ui, &mut s.theme, t, t.label());
                    }
                });
            });
            ui.separator();
            carbon::in_menu(ui, |ui| {
                ui.add_enabled(starts >= 2, Checkbox::new(align, "Align files by recording start"))
                    .on_hover_text(
                        "Place each file's series at its recording's start time relative to \
                         the earliest file, rather than every file from 0",
                    )
                    .on_disabled_hover_text(
                        "Needs two or more files that know when they were recorded",
                    );
            });
            ui.separator();
            load_dbc = ui
                .add_enabled(can > 0, egui::Button::new("Load DBC for all files…"))
                .on_hover_text(format!(
                    "Decode the CAN frames of every open file that holds them ({can}) with a \
                     DBC file. The DBC button beside a file in the list loads one for that \
                     file alone."
                ))
                .on_disabled_hover_text("No open file holds CAN frames")
                .clicked();
            if load_dbc {
                ui.close();
            }
            ui.separator();
            // A plain item, not a submenu: the table it opens holds dropdowns, and egui
            // closes a menu as soon as one of them is clicked. It opens a window instead.
            let units_item = ui
                .button("Units Menu")
                .on_hover_text("Quantities that convert of their own accord, and their units");
            last.units_item = Some(units_item.rect);
            open_units = units_item.clicked();
            if open_units {
                ui.close();
            }
            ui.separator();
            ui.menu_button("Plot settings", |ui| {
                ui.spacing_mut().button_padding = egui::vec2(12.0, 4.0);
                carbon::in_menu(ui, |ui| {
                    carbon::checkbox(ui, &mut s.auto_fit_other, "Auto Fit Other").on_hover_text(
                        "When a plot is zoomed or moved, the other plots fit their y axis to the \
                         time they now show. Off, they keep their y axis. Their time follows \
                         either way, and the plot under the pointer never refits.",
                    )
                });
                ui.separator();
                menu_heading(ui, "Lines");
                carbon::in_menu(ui, |ui| {
                    for m in LineMode::ALL {
                        carbon::radio_value(ui, &mut s.line_mode, m, m.label())
                            .on_hover_text(m.hint());
                    }
                });
                ui.separator();
                carbon::in_menu(ui, |ui| {
                    carbon::checkbox(ui, &mut s.antialias, "Antialiasing").on_hover_text(
                        "Smooth edges, which egui feathers; off, plotcore's own triangles, \
                         sharper and a little cheaper with very many lines",
                    )
                });
                ui.separator();
                menu_heading(ui, "Colours");
                for name in plotcore::palette_names() {
                    let colours = crate::app::palette(&name, dark);
                    carbon::in_menu(ui, |ui| {
                        ui.horizontal(|ui| {
                            carbon::radio_value(
                                ui,
                                &mut s.palette,
                                name.clone(),
                                palette_label(&name),
                            );
                            let n = colours.len().min(10);
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(12.0 * n as f32, 12.0),
                                Sense::hover(),
                            );
                            for (i, c) in colours.iter().take(n).enumerate() {
                                let r = Rect::from_min_size(
                                    rect.min + egui::vec2(12.0 * i as f32, 0.0),
                                    egui::vec2(12.0, 12.0),
                                );
                                ui.painter().rect_filled(
                                    r,
                                    CornerRadius::ZERO,
                                    plotcore_egui::colour(*c),
                                );
                            }
                        })
                    });
                }
            });
        });
    if s != app.settings {
        app.set_settings(s);
    }
    app.chrome = last;
    if open_units {
        app.units_window = true;
    }
    if load_dbc {
        app.act(Action::DbcDialogAll);
    }
}

/// Where the Options menu drew its own widgets last frame. The self-test drives the Units
/// menu through egui headless, and can only click where something is: these are its coordinates.
#[derive(Clone, Debug, Default)]
pub struct Last {
    /// The Options button in the header.
    pub options: Option<egui::Rect>,
    /// The "Units Menu" item of the open menu, and the table it opens.
    pub units_item: Option<egui::Rect>,
    pub units: Option<units::MenuGeom>,
}

/// A palette's name as a person writes it: `tol muted` is Tol muted, `safe` is
/// Safe (colour-blind).
fn palette_label(name: &str) -> String {
    match name {
        "safe" => "Safe (colour-blind, both themes)".to_owned(),
        "okabe-ito" => "Okabe-Ito".to_owned(),
        _ => {
            let mut c = name.chars();
            c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
        }
    }
}

/// The × that closes or removes something: Carbon's close icon as a ghost button.
pub fn close_button(ui: &mut Ui, rect: Rect, id: egui::Id, hint: &str) -> egui::Response {
    carbon::icon_button_at(ui, rect, id, Icon::Close).on_hover_text(hint)
}

/// A notice's icon and text, in a line.
fn notice(ui: &mut Ui, text: &str, error: bool, t: &Tokens) {
    let severity = if error { Severity::Error } else { Severity::Info };
    let (colour, icon, inner) = severity.look(t);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        carbon::paint_filled(ui.painter(), r, icon, colour, inner);
        ui.label(RichText::new(text).size(carbon::LABEL).color(t.text_primary));
    });
}

pub fn status_bar(ui: &mut Ui, app: &mut App) {
    let t = carbon::of(ui);
    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let busy = app.jobs.busy();
        let opening: Vec<String> = app
            .files
            .iter()
            .filter(|f| matches!(f.status, Status::Opening | Status::Loading) || f.dbc_busy)
            .map(|f| f.name())
            .collect();
        if busy > 0 {
            ui.add(carbon::spinner(ui, 12.0));
            let text = if opening.is_empty() {
                "Reading…".to_owned()
            } else {
                format!("Reading {}…", opening.join(", "))
            };
            ui.label(RichText::new(text).size(carbon::LABEL).color(t.text_secondary));
            ui.add_space(12.0);
        }
        if let Some(last) = app.notices.last().cloned() {
            ui.scope(|ui| notice(ui, &last.text, last.error, t)).response.on_hover_ui(|ui| {
                for n in app.notices.iter().rev().take(20) {
                    notice(ui, &n.text, n.error, t);
                }
            });
            if carbon::icon_button(ui, Icon::Close, 20.0).on_hover_text("Dismiss").clicked() {
                app.notices.clear();
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let cached: usize =
                app.files.iter().filter_map(|f| f.handle.as_ref()).map(|h| h.cache_bytes()).sum();
            let counts = format!(
                "{} files · {} plotted · {} cached",
                app.files.len(),
                app.pane.model.count(),
                text::bytes(cached as u64)
            );
            ui.label(carbon::numbers_in(&counts, carbon::LABEL, t.text_secondary))
                .on_hover_text("Samples read stay in memory until their file is closed");
        });
    });
}

/// The letter of a format's badge and the format's name.
pub fn badge(kind: Option<FileKind>) -> (&'static str, &'static str) {
    match kind {
        Some(FileKind::Mdf) => ("M", "MDF"),
        Some(FileKind::Rpc3) => ("R", "RPC III"),
        Some(FileKind::Parquet) => ("P", "Parquet"),
        Some(FileKind::Other) => ("?", "other"),
        None => ("…", "not open yet"),
    }
}

/// The Carbon tag colour of a format's badge: each format its own.
pub fn badge_tag(t: &Tokens, kind: Option<FileKind>) -> Tag {
    match kind {
        Some(FileKind::Mdf) => t.tag_blue,
        Some(FileKind::Rpc3) => t.tag_purple,
        Some(FileKind::Parquet) => t.tag_teal,
        Some(FileKind::Other) => t.tag_magenta,
        None => t.tag_gray,
    }
}

pub fn paint_badge(ui: &Ui, rect: Rect, kind: Option<FileKind>) {
    let tag = badge_tag(carbon::of(ui), kind);
    let (letter, _) = badge(kind);
    ui.painter().rect_filled(rect, CornerRadius::same(2), tag.background);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        carbon::semibold(rect.height() * 0.7),
        tag.text,
    );
}
