//! What is around the three panels: the bar at the top, the status line at the bottom, and
//! the small badges that tell file formats apart.

use egui::{Align2, Color32, CornerRadius, FontId, Rect, Ui};

use crate::app::{Action, App};
use crate::files::{FileKind, Status};
use crate::settings::{LineMode, Theme};
use crate::text;

pub fn top_bar(ui: &mut Ui, app: &mut App) {
    ui.horizontal(|ui| {
        if ui
            .button("📂 Open…")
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
    let response = ui
        .add(egui::Button::new(format!("{} {}", theme.icon(), theme.label())).frame(false))
        .on_hover_text(format!("Theme: {}. Click for {}.", theme.label(), next.label()));
    if response.clicked() {
        let mut s = app.settings.clone();
        s.theme = next;
        app.set_settings(s);
    }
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
    let align = &mut app.pane.align_starts;
    ui.menu_button("Options", |ui| {
        ui.label(egui::RichText::new("Theme").strong());
        ui.horizontal(|ui| {
            for t in Theme::ALL {
                ui.radio_value(&mut s.theme, t, format!("{} {}", t.icon(), t.label()));
            }
        });
        ui.separator();
        ui.add_enabled(starts >= 2, egui::Checkbox::new(align, "Align files by recording start"))
            .on_hover_text(
                "Place each file's series at its recording's start time relative to the \
                 earliest file, rather than every file from 0",
            )
            .on_disabled_hover_text("Needs two or more files that know when they were recorded");
        ui.separator();
        load_dbc = ui
            .add_enabled(can > 0, egui::Button::new("Load DBC for all files…"))
            .on_hover_text(format!(
                "Decode the CAN frames of every open file that holds them ({can}) with a DBC \
                 file. The DBC button beside a file in the list loads one for that file alone."
            ))
            .on_disabled_hover_text("No open file holds CAN frames")
            .clicked();
        ui.separator();
        ui.menu_button("Plot settings", |ui| {
            ui.checkbox(&mut s.auto_fit_other, "Auto Fit Other").on_hover_text(
                "When a plot is zoomed or moved, the other plots fit their y axis to the time \
                 they now show. Off, they keep their y axis. Their time follows either way, and \
                 the plot under the pointer never refits.",
            );
            ui.separator();
            ui.label(egui::RichText::new("Lines").strong());
            for m in LineMode::ALL {
                ui.radio_value(&mut s.line_mode, m, m.label()).on_hover_text(m.hint());
            }
            ui.separator();
            ui.checkbox(&mut s.antialias, "Antialiasing").on_hover_text(
                "Smooth edges, which egui feathers; off, plotcore's own triangles, sharper and \
                 a little cheaper with very many lines",
            );
            ui.separator();
            ui.label(egui::RichText::new("Colours").strong());
            let dark = ui.visuals().dark_mode;
            for name in plotcore::palette_names() {
                let colours = crate::app::palette(&name, dark);
                ui.horizontal(|ui| {
                    ui.radio_value(&mut s.palette, name.clone(), palette_label(&name));
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(10.0 * colours.len().min(10) as f32, 12.0),
                        egui::Sense::hover(),
                    );
                    for (i, c) in colours.iter().take(10).enumerate() {
                        let r = Rect::from_min_size(
                            rect.min + egui::vec2(10.0 * i as f32, 1.0),
                            egui::vec2(9.0, 10.0),
                        );
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(2),
                            plotcore_egui::colour(*c),
                        );
                    }
                });
            }
        });
    });
    if s != app.settings {
        app.set_settings(s);
    }
    if load_dbc {
        app.act(Action::DbcDialogAll);
    }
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

/// The 🗙 that closes or removes something: weak, red under the pointer, as in the file list.
pub fn close_button(ui: &mut Ui, rect: Rect, id: egui::Id, hint: &str) -> egui::Response {
    let response = ui.interact(rect, id, egui::Sense::click());
    let colour = if response.hovered() {
        ui.visuals().error_fg_color
    } else {
        ui.visuals().weak_text_color()
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "🗙",
        FontId::proportional(12.5),
        colour,
    );
    response.on_hover_text(hint)
}

pub fn status_bar(ui: &mut Ui, app: &mut App) {
    ui.horizontal(|ui| {
        let busy = app.jobs.busy();
        let opening: Vec<String> = app
            .files
            .iter()
            .filter(|f| matches!(f.status, Status::Opening | Status::Loading) || f.dbc_busy)
            .map(|f| f.name())
            .collect();
        if busy > 0 {
            ui.add(egui::Spinner::new().size(12.0));
            if opening.is_empty() {
                ui.label("Reading…");
            } else {
                ui.label(format!("Reading {}…", opening.join(", ")));
            }
            ui.separator();
        }
        if let Some(last) = app.notices.last().cloned() {
            let colour =
                if last.error { ui.visuals().error_fg_color } else { ui.visuals().text_color() };
            let label = ui.label(egui::RichText::new(&last.text).color(colour)).on_hover_ui(|ui| {
                for n in app.notices.iter().rev().take(20) {
                    let c = if n.error {
                        ui.visuals().error_fg_color
                    } else {
                        ui.visuals().text_color()
                    };
                    ui.label(egui::RichText::new(&n.text).color(c));
                }
            });
            let _ = label;
            if ui.small_button("🗙").on_hover_text("Dismiss").clicked() {
                app.notices.clear();
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let cached: usize =
                app.files.iter().filter_map(|f| f.handle.as_ref()).map(|h| h.cache_bytes()).sum();
            ui.label(format!(
                "{} files · {} plotted · {} cached",
                app.files.len(),
                app.pane.model.count(),
                text::bytes(cached as u64)
            ))
            .on_hover_text("Samples read stay in memory until their file is closed");
        });
    });
}

/// The colour and letters of a format's badge.
pub fn badge_style(kind: Option<FileKind>) -> (Color32, &'static str, &'static str) {
    match kind {
        Some(FileKind::Mdf) => (Color32::from_rgb(0x2f, 0x6f, 0xd6), "M", "MDF"),
        Some(FileKind::Rpc3) => (Color32::from_rgb(0xd9, 0x77, 0x06), "R", "RPC III"),
        Some(FileKind::Parquet) => (Color32::from_rgb(0x2e, 0x9e, 0x5b), "P", "Parquet"),
        Some(FileKind::Other) => (Color32::from_rgb(0x8a, 0x5c, 0xd6), "?", "other"),
        None => (Color32::from_gray(120), "…", "not open yet"),
    }
}

pub fn paint_badge(ui: &Ui, rect: Rect, kind: Option<FileKind>) {
    let (colour, letter, _) = badge_style(kind);
    let rect = rect.shrink(1.0);
    ui.painter().rect_filled(rect, CornerRadius::same(3), colour);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        FontId::proportional(rect.height() * 0.72),
        Color32::WHITE,
    );
}

/// The ⚠ beside a series or file whose time is a guess.
pub const WARN: &str = "⚠";

pub fn warn_colour(ui: &Ui) -> Color32 {
    ui.visuals().warn_fg_color
}
