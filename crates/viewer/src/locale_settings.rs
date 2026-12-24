//! Options ▸ Language & Formatting: the language of the app, and how numbers and times are written.

use egui::{Context, Rect, Ui};

use crate::carbon::{self, Hint};
use crate::i18n::{Decimal, Lang, LocaleSettings, Pick, Sheet};
use crate::settings::Settings;
use crate::tr;

const MODAL_W: f32 = 480.0;

/// What is picked in the dialog, not applied yet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draft {
    pub locale: LocaleSettings,
    pub only_seconds: bool,
}

impl Draft {
    pub fn new(s: &Settings) -> Draft {
        Draft { locale: s.locale, only_seconds: s.only_seconds }
    }

    /// `s` with this in place of what it has.
    pub fn over(self, s: &Settings) -> Settings {
        Settings { locale: self.locale, only_seconds: self.only_seconds, ..s.clone() }
    }
}

/// Where the dialog drew its widgets last frame, for the tests to click on.
#[derive(Clone, Debug)]
pub struct Geom {
    /// The system's language, then each of the app's.
    pub languages: Vec<Rect>,
    pub decimals: Vec<Rect>,
    pub sheets: Vec<Rect>,
    /// As a clock, and as seconds.
    pub times: Vec<Rect>,
    pub discard: Rect,
    pub apply: Rect,
}

impl Default for Geom {
    fn default() -> Geom {
        let none = Rect::NOTHING;
        let (languages, decimals, sheets, times) = Default::default();
        Geom { languages, decimals, sheets, times, discard: none, apply: none }
    }
}

/// The dialog, with what is picked in it. Some(true) when that is to be applied, Some(false) when it is
/// to be thrown away, and None while it is open.
pub fn window(ctx: &Context, draft: &mut Draft, geom: &mut Geom) -> Option<bool> {
    let mut answer = None;
    let modal = carbon::modal(ctx, "language and formatting", MODAL_W, |ui| {
        carbon::modal_body(ui, tr!("options-locale"), |ui| {
            language(ui, draft, geom);
            ui.add_space(16.0);
            formats(ui, draft, geom);
            ui.add_space(8.0);
        });
        let (discard, apply) = (tr!("common-discard"), tr!("common-apply"));
        let [discard, apply] = carbon::modal_buttons(ui, MODAL_W, discard, apply);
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
    answer
}

fn language(ui: &mut Ui, draft: &mut Draft, geom: &mut Geom) {
    ui.label(carbon::key(ui, tr!("options-language")));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let system = tr!("options-language-system", language = Pick::System.lang().is().name);
        // Each in its own language: it is looked for by somebody who does not read the others.
        let named = Lang::all().map(|lang| (Pick::Of(lang), lang.is().name.to_owned()));
        for (pick, name) in std::iter::once((Pick::System, system)).chain(named) {
            let radio = carbon::radio_value(ui, &mut draft.locale.language, pick, name);
            geom.languages.push(radio.rect);
        }
    });
}

fn formats(ui: &mut Ui, draft: &mut Draft, geom: &mut Geom) {
    let gap = 12.0;
    ui.label(carbon::key(ui, tr!("options-decimal")));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        for decimal in Decimal::ALL {
            let name = match decimal {
                Decimal::Point => tr!("options-decimal-point"),
                Decimal::Comma => tr!("options-decimal-comma"),
            };
            let radio = carbon::radio_value(ui, &mut draft.locale.decimal, decimal, name);
            geom.decimals.push(radio.rect);
        }
    });
    carbon::helper(ui, tr!("options-decimal.hint"));

    ui.add_space(gap);
    ui.label(carbon::key(ui, tr!("options-times")));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let clock = tr!("options-times-clock", example = clock(draft.locale.decimal));
        let seconds = tr!("options-times-seconds", example = seconds(draft.locale.decimal));
        for (only, name) in [(false, clock), (true, seconds)] {
            let radio = carbon::radio_value(ui, &mut draft.only_seconds, only, name);
            geom.times.push(radio.hint(tr!("options-times.hint")).rect);
        }
    });

    ui.add_space(gap);
    ui.label(carbon::key(ui, tr!("options-sheet")));
    ui.vertical(|ui| {
        for sheet in Sheet::ALL {
            let name = match sheet {
                Sheet::Point => tr!("options-sheet-point"),
                Sheet::Comma => tr!("options-sheet-comma"),
            };
            let radio = carbon::radio_value(ui, &mut draft.locale.sheet, sheet, name);
            geom.sheets.push(radio.rect);
        }
    });
    carbon::helper(ui, tr!("options-sheet.hint"));
}

/// A time over an hour, as it is written with that before its decimals.
fn clock(decimal: Decimal) -> String {
    format!("1:02:05{}5", decimal.sign())
}

/// And the same in seconds.
fn seconds(decimal: Decimal) -> String {
    format!("3725{}5 s", decimal.sign())
}
