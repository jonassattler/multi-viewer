//! Options ▸ About: which version this is, and the licences of it and of what it is made of.
//!
//! The licences are in the executable because it is released on its own, and they ask to be
//! passed on with it. `multi-viewer --licenses` prints the same.

use std::sync::OnceLock;

use egui::{Rect, RichText};

use crate::carbon::{self, Button};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const LICENSE: &str = include_str!("../../../LICENSE");
/// Of the libraries, fonts and icons in the executable: `packaging/licenses.sh` writes it.
pub const THIRD_PARTY: &str = include_str!("../../../THIRD-PARTY-LICENSES.txt");

const MODAL_W: f32 = 720.0;
const TEXT: f32 = 12.0;
const ROW_H: f32 = 16.0;
/// What of the dialog is not the licences: in a low window those are shown in less.
const AROUND: f32 = 260.0;
/// How many characters of IBM Plex Mono at [`TEXT`] go beside the scroll bar.
const COLUMNS: usize = 90;

/// Where the dialog was drawn last frame, for the self-test.
#[derive(Clone, Copy, Debug)]
pub struct Geom {
    pub rect: Rect,
    pub text: Rect,
    pub close: Rect,
    /// The first and the last line of the licences that were drawn, of so many.
    pub lines: [usize; 3],
}

/// The licences as lines that fit the dialog: thousands, of which only those seen are drawn.
fn lines() -> &'static [&'static str] {
    static LINES: OnceLock<Vec<&'static str>> = OnceLock::new();
    LINES.get_or_init(|| {
        let mut out = Vec::new();
        for line in LICENSE.lines().chain(["", ""]).chain(THIRD_PARTY.lines()) {
            fold(line, COLUMNS, &mut out);
        }
        out
    })
}

/// A line in parts of at most `most` characters, broken at spaces where it has them.
fn fold<'a>(mut line: &'a str, most: usize, out: &mut Vec<&'a str>) {
    while let Some((end, _)) = line.char_indices().nth(most) {
        // The space may be right behind the last character that fits.
        let space = line[..end].rfind(' ').filter(|&at| !line[..at].trim().is_empty());
        let at = if line[end..].starts_with(' ') { end } else { space.unwrap_or(end) };
        out.push(&line[..at]);
        line = line[at..].trim_start();
    }
    out.push(line);
}

/// The dialog, over everything else. Whether it stays open.
pub fn window(ctx: &egui::Context, geom: &mut Option<Geom>) -> bool {
    let mut open = true;
    let (mut text, mut seen) = (Rect::NOTHING, [0; 3]);
    let modal = carbon::modal(ctx, "about", MODAL_W, |ui| {
        carbon::modal_body(ui, "About multi-viewer", |ui| {
            ui.label(format!("Version {VERSION}"));
            ui.label("Copyright (c) 2026, Jonas Sattler. Under the BSD 3-Clause License.");
            ui.hyperlink(env!("CARGO_PKG_REPOSITORY"));
            ui.add_space(8.0);
            ui.label(carbon::key(ui, "Licenses of multi-viewer and of what it is made of"));
            let most = (ui.ctx().content_rect().height() - AROUND).clamp(4.0 * ROW_H, 400.0);
            let lines = lines();
            ui.spacing_mut().item_spacing.y = 0.0;
            text = egui::ScrollArea::vertical()
                .max_height(most)
                .auto_shrink(false)
                .show_rows(ui, ROW_H, lines.len(), |ui, rows| {
                    seen = [rows.start, rows.end.saturating_sub(1), lines.len()];
                    for line in &lines[rows] {
                        let text = RichText::new(*line).font(carbon::mono(TEXT));
                        let size = egui::vec2(ui.available_width(), ROW_H);
                        let label = egui::Label::new(text).extend();
                        let left = egui::Layout::left_to_right(egui::Align::Center);
                        ui.allocate_ui_with_layout(size, left, |ui| ui.add(label));
                    }
                })
                .inner_rect;
        });
        let [close] = carbon::button_row(ui, MODAL_W, [(Button::primary("Close"), true)]);
        open = !close.clicked();
        close.rect
    });
    if modal.is_top_modal && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        open = false;
    }
    *geom = Some(Geom { rect: modal.response.rect, text, close: modal.inner, lines: seen });
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_are_folded_and_nothing_is_lost() {
        let parts = |line, most| {
            let mut out = Vec::new();
            fold(line, most, &mut out);
            out
        };
        assert_eq!(parts("", 5), [""]);
        assert_eq!(parts("one two three", 7), ["one two", "three"]);
        assert_eq!(parts("one two three", 6), ["one", "two", "three"]);
        assert_eq!(parts("ééééééé", 3), ["ééé", "ééé", "é"]);
        assert_eq!(parts("   indented", 5), ["   in", "dente", "d"]);
        let words = |text: &str| text.split_whitespace().count();
        let all: usize = lines().iter().map(|l| words(l)).sum();
        assert!(lines().iter().all(|l| l.chars().count() <= COLUMNS));
        // A word that is longer than a line counts as several.
        assert!(all >= words(LICENSE) + words(THIRD_PARTY));
    }

    #[test]
    fn the_licences_are_of_what_is_in_the_executable() {
        for of in ["IBM Plex", "plotcore", "The Apache Software Foundation", "The HDF Group"] {
            assert!(THIRD_PARTY.contains(of), "{of}");
        }
    }
}
