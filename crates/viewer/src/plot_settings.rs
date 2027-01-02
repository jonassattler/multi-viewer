//! Options ▸ Plot Settings: how every plot is drawn, and what it says. A dialog over everything
//! else; what is picked in it is the plots' once it is applied.

use egui::{Color32, Context, CornerRadius, Rect, Sense, Stroke, Ui, Vec2};

use crate::analysis::arrange::{field_of_dialog, Ways};
use crate::carbon::{self, Hint};
use crate::colourmap::{self, Scheme};
use crate::export::ui::legend_fields;
use crate::files::DISTINCT_MOST;
use crate::layout::{Arrangement, GroupMode, Grouped};
use crate::names::Legend;
use crate::settings::{LineMode, LineWidths, Settings};
use crate::tab::Tab;
use crate::tr;

/// What is picked in the dialog, not applied yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub lines: LineWidths,
    pub line_mode: LineMode,
    pub few_values: u32,
    pub antialias: bool,
    pub auto_fit_other: bool,
    pub units_in_readout: bool,
    pub legend: Legend,
    pub outline_selected: bool,
    pub grouped: Grouped,
    pub palette: String,
}

impl Draft {
    pub fn new(s: &Settings) -> Draft {
        Draft {
            lines: s.lines,
            line_mode: s.line_mode,
            few_values: s.few_values,
            antialias: s.antialias,
            auto_fit_other: s.auto_fit_other,
            units_in_readout: s.units_in_readout,
            legend: s.legend,
            outline_selected: s.outline_selected,
            grouped: s.grouped,
            palette: s.palette.clone(),
        }
    }

    /// `s` with this in place of what it has.
    pub fn over(self, s: &Settings) -> Settings {
        let Draft {
            lines,
            line_mode,
            few_values,
            antialias,
            auto_fit_other,
            units_in_readout,
            legend,
            outline_selected,
            grouped,
            palette,
        } = self;
        Settings {
            lines,
            line_mode,
            few_values,
            antialias,
            auto_fit_other,
            units_in_readout,
            legend,
            outline_selected,
            grouped,
            palette,
            ..s.clone()
        }
    }
}

/// Where the dialog drew its widgets last frame, for the tests to click on.
#[derive(Clone, Debug)]
pub struct Geom {
    pub rect: Rect,
    /// The widths of lines: in one colour, and in a colour map.
    pub widths: [Rect; 2],
    pub modes: [Rect; LineMode::ALL.len()],
    /// Up to how many different values a staircase is drawn.
    pub few_values: Rect,
    pub antialias: Rect,
    pub outline_selected: Rect,
    pub auto_fit_other: Rect,
    pub units_in_readout: Rect,
    /// What legends say, of the file and of the series, and the entries of the list that is open.
    pub legend: [Rect; 2],
    pub legend_list: Vec<(String, Rect)>,
    /// How groups are drawn, over time and in the Analysis tab, and the entries of that list.
    pub grouped: [Rect; 2],
    pub grouped_list: Vec<(String, Rect)>,
    pub palettes: Vec<(String, Rect)>,
    pub discard: Rect,
    pub apply: Rect,
}

impl Default for Geom {
    fn default() -> Geom {
        let none = Rect::NOTHING;
        Geom {
            rect: none,
            widths: [none; 2],
            modes: [none; LineMode::ALL.len()],
            few_values: none,
            antialias: none,
            outline_selected: none,
            auto_fit_other: none,
            units_in_readout: none,
            legend: [none; 2],
            legend_list: Vec::new(),
            grouped: [none; 2],
            grouped_list: Vec::new(),
            palettes: Vec::new(),
            discard: none,
            apply: none,
        }
    }
}

const MODAL_W: f32 = 776.0;
/// Its two columns, the second one the palettes' and the groups', and what is between them.
const LEFT_W: f32 = 336.0;
const COLUMN_GAP: f32 = 32.0;
/// What of the dialog is not these: in a window too short for them, they scroll.
const AROUND: f32 = 220.0;
/// Between two parts of a column.
const PART_GAP: f32 = 16.0;
const FIELD_W: f32 = 88.0;
const FIELD_H: f32 = 32.0;
/// A colour of a palette, and how many of one are seen.
const SWATCH: f32 = 12.0;
const SWATCHES: usize = 10;

/// The dialog. Some(true) when the draft is to be applied, Some(false) when it is to be thrown
/// away, as with Escape, and None while it is open.
pub fn window(ctx: &Context, draft: &mut Draft, dark: bool, geom: &mut Geom) -> Option<bool> {
    let mut answer = None;
    let modal = carbon::modal(ctx, "plot settings", MODAL_W, |ui| {
        carbon::modal_body(ui, tr!("chrome-plot-settings"), |ui| {
            let most = (ui.ctx().content_rect().height() - AROUND).max(120.0);
            egui::ScrollArea::vertical().max_height(most).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = COLUMN_GAP;
                    ui.vertical(|ui| {
                        ui.set_width(LEFT_W);
                        of_lines(ui, draft, dark, geom);
                        ui.add_space(PART_GAP);
                        of_values(ui, draft, geom);
                    });
                    ui.vertical(|ui| {
                        palettes(ui, draft, dark, geom);
                        ui.add_space(PART_GAP);
                        of_groups(ui, draft, dark, geom);
                    });
                });
            });
        });
        let [discard, apply] =
            carbon::modal_buttons(ui, MODAL_W, tr!("common-discard"), tr!("common-apply"));
        if discard.clicked() {
            answer = Some(false);
        }
        if apply.clicked() {
            answer = Some(true);
        }
        (geom.discard, geom.apply) = (discard.rect, apply.rect);
    });
    if answer.is_none() && carbon::left(&modal) {
        answer = Some(false);
    }
    geom.rect = modal.response.rect;
    answer
}

/// How lines are drawn.
fn of_lines(ui: &mut Ui, draft: &mut Draft, dark: bool, geom: &mut Geom) {
    ui.label(carbon::key(ui, tr!("options-line-width")));
    let one = crate::app::palette(&draft.palette, dark).first().copied();
    let one = one.map_or(ui.visuals().text_color(), plotcore_egui::colour);
    let rows = [
        (&mut draft.lines.one, tr!("plots-one-color"), tr!("options-line-one.hint")),
        (&mut draft.lines.mapped, tr!("plots-color-map"), tr!("options-line-mapped.hint")),
    ];
    for (n, (width, name, hint)) in rows.into_iter().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let value = carbon::number(width)
                .range(LineWidths::RANGE)
                .speed(0.02)
                .max_decimals(2)
                .suffix(" px")
                .update_while_editing(false);
            let field = carbon::number_field(ui, Vec2::new(FIELD_W, FIELD_H), value);
            geom.widths[n] = field.rect;
            field.hint(hint);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(72.0, FIELD_H), Sense::hover());
            if n == 0 {
                ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(*width, one));
            } else {
                // A plot of it has such colours, one after the other.
                let colours = &Scheme::Viridis.ramp();
                mapped_line(ui, rect, colours, *width);
            }
            ui.add(egui::Label::new(name).extend()).hint(hint);
        });
    }
    ui.add_space(PART_GAP - 8.0);
    ui.label(carbon::key(ui, tr!("options-lines")));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        geom.modes = LineMode::ALL.map(|m| {
            let radio = carbon::radio_value(ui, &mut draft.line_mode, m, m.label());
            let rect = radio.rect;
            radio.hint(m.hint());
            rect
        });
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let value = carbon::number(&mut draft.few_values)
            .range(0..=DISTINCT_MOST)
            .speed(1.0)
            .update_while_editing(false);
        let field = carbon::number_field(ui, Vec2::new(FIELD_W, FIELD_H), value);
        geom.few_values = field.rect;
        let hint = tr!("options-staircase.hint");
        field.hint(hint);
        ui.add(egui::Label::new(tr!("options-staircase")).extend()).hint(hint);
    });
    let smooth = carbon::checkbox(ui, &mut draft.antialias, tr!("options-smooth"));
    geom.antialias = smooth.rect;
    smooth.hint(tr!("options-smooth.hint"));
    let outline = carbon::checkbox(ui, &mut draft.outline_selected, tr!("options-outline"));
    geom.outline_selected = outline.rect;
    outline.hint(tr!("options-outline.hint"));
}

/// A line in the colours of its values, from the first to the last.
fn mapped_line(ui: &Ui, rect: Rect, colours: &[Color32], width: f32) {
    let line = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), width));
    colourmap::paint_ramp(ui.painter(), line, colours, false);
}

/// What plots show of their values, and what they say.
fn of_values(ui: &mut Ui, draft: &mut Draft, geom: &mut Geom) {
    ui.label(carbon::key(ui, tr!("options-values")));
    let fit = carbon::checkbox(ui, &mut draft.auto_fit_other, tr!("options-fit-others"));
    geom.auto_fit_other = fit.rect;
    fit.hint(tr!("options-fit-others.hint"));
    let units = carbon::checkbox(ui, &mut draft.units_in_readout, tr!("options-readout-units"));
    geom.units_in_readout = units.rect;
    units.hint(tr!("options-readout-units.hint"));
    ui.add_space(PART_GAP - 8.0);
    let width = (LEFT_W - 8.0) / 2.0;
    geom.legend = legend_fields(ui, &mut draft.legend, width, false, &mut geom.legend_list);
}

/// How plots are drawn once they are put together, in each of the tabs that have groups.
fn of_groups(ui: &mut Ui, draft: &mut Draft, dark: bool, geom: &mut Geom) {
    ui.spacing_mut().item_spacing.y = 4.0;
    let palette: Vec<Color32> =
        crate::app::palette(&draft.palette, dark).into_iter().map(plotcore_egui::colour).collect();
    let Grouped { over_time, analysis } = &mut draft.grouped;
    let mut like = Arrangement::like(*over_time);
    let rows =
        [(Tab::TimeSeries, Ways::OverTime, &mut like), (Tab::Analysis, Ways::OnAPage, analysis)];
    for (n, (tab, ways, of)) in rows.into_iter().enumerate() {
        ui.label(carbon::key(ui, tr!("options-grouped", tab = tab.label())))
            .hint(tr!("options-grouped.hint"));
        let size = Vec2::new(ui.available_width(), FIELD_H);
        geom.grouped[n] = field_of_dialog(ui, ways, of, &palette, size, &mut geom.grouped_list);
        ui.add_space(PART_GAP - 8.0);
    }
    *over_time = GroupMode::like(like).unwrap_or(*over_time);
}

/// The palettes that plots take their colours from, one under the other.
fn palettes(ui: &mut Ui, draft: &mut Draft, dark: bool, geom: &mut Geom) {
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.label(carbon::key(ui, tr!("plots-colors")));
    let right = ui.max_rect().right();
    for name in crate::app::palette_names() {
        let colours = crate::app::palette(&name, dark);
        ui.horizontal(|ui| {
            let label = palette_label(&name);
            let radio = carbon::radio_value(ui, &mut draft.palette, name.clone(), label);
            let side = SWATCH * SWATCHES as f32;
            let at = egui::pos2(right - side, radio.rect.center().y - SWATCH / 2.0);
            for (i, c) in colours.iter().take(SWATCHES).enumerate() {
                let min = at + Vec2::new(SWATCH * i as f32, 0.0);
                let one = Rect::from_min_size(min, Vec2::splat(SWATCH));
                ui.painter().rect_filled(one, CornerRadius::ZERO, plotcore_egui::colour(*c));
            }
            geom.palettes.push((name, radio.rect));
        });
    }
}

/// A palette's name as a person writes it: `tol muted` is Tol muted, `safe` is Safe
/// (colour-blind).
fn palette_label(name: &str) -> String {
    match name {
        "safe" => tr!("options-palette-safe").to_owned(),
        "carbon" => tr!("options-palette-carbon").to_owned(),
        "okabe-ito" => "Okabe-Ito".to_owned(),
        _ => {
            let mut c = name.chars();
            c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_changes_what_the_dialog_is_for_and_nothing_else() {
        let was = Settings { multi_cursor: true, map_share: 0.3, ..Settings::default() };
        assert_eq!(Draft::new(&was).over(&was), was);
        let draft = Draft {
            lines: LineWidths { one: 3.0, mapped: 4.0 },
            few_values: 16,
            outline_selected: false,
            grouped: Grouped { over_time: GroupMode::Same, analysis: Arrangement::Beside },
            palette: "tol muted".into(),
            ..Draft::new(&was)
        };
        let now = draft.clone().over(&was);
        assert_eq!(Draft::new(&now), draft);
        let back = Settings {
            lines: was.lines,
            few_values: was.few_values,
            outline_selected: was.outline_selected,
            grouped: was.grouped,
            palette: was.palette.clone(),
            ..now
        };
        assert_eq!(back, was);
    }
}
