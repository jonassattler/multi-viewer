//! Options ▸ Table Settings: what the tables of KPIs show their values as.

use egui::{Context, Rect};

use crate::carbon::{self, Hint};

const MODAL_W: f32 = 400.0;

/// Where the dialog drew its widgets last frame, for the tests to click on.
#[derive(Clone, Copy, Debug)]
pub struct Geom {
    pub percent: Rect,
    pub discard: Rect,
    pub apply: Rect,
}

impl Default for Geom {
    fn default() -> Geom {
        let none = Rect::NOTHING;
        Geom { percent: none, discard: none, apply: none }
    }
}

/// The dialog, with whether relative values are percentages as it is picked. Some(true) when that is
/// to be applied, Some(false) when it is to be thrown away, and None while it is open.
pub fn window(ctx: &Context, percent: &mut bool, geom: &mut Geom) -> Option<bool> {
    let mut answer = None;
    let modal = carbon::modal(ctx, "table settings", MODAL_W, |ui| {
        carbon::modal_body(ui, "Table Settings", |ui| {
            let tick = carbon::checkbox(ui, percent, "Relative Values as Percent");
            geom.percent = tick.rect;
            tick.hint(
                "What all values of a table are relative to is 100%. Off, it is 1. Values that \
                 are divided by one in another unit are never percentages",
            );
            ui.add_space(8.0);
        });
        let [discard, apply] = carbon::modal_buttons(ui, MODAL_W, "Discard", "Apply");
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
