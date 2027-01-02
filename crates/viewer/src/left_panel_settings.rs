//! Options ▸ Left Panel Settings: whether the open files have a list of their own there, and how the
//! channels are arranged at the start. Each is set by the same controls as in the panel itself
//! ([`arrange`]), which has it once it is applied.

use egui::{Context, Rect, Ui};

use crate::carbon::{self, Hint};
use crate::channels::By;
use crate::settings::LeftPanel;
use crate::tr;
use crate::tree::arrange::{self, Which};

/// Where the dialog drew its widgets last frame, for the tests to click on.
#[derive(Clone, Debug)]
pub struct Geom {
    pub rect: Rect,
    pub open_files: Rect,
    pub arrange: arrange::Drawn,
    pub discard: Rect,
    pub apply: Rect,
}

impl Default for Geom {
    fn default() -> Geom {
        let (none, arrange) = (Rect::NOTHING, arrange::Drawn::default());
        Geom { rect: none, open_files: none, arrange, discard: none, apply: none }
    }
}

const MODAL_W: f32 = 520.0;
/// Between two parts, and between what belongs together.
const PART_GAP: f32 = 24.0;
const GAP: f32 = 8.0;
/// What is over and under the parts, the heading and the buttons, and around the dialog.
const AROUND: f32 = 200.0;

/// The dialog. Some(true) when the draft is to be applied, Some(false) when it is to be thrown
/// away, as with Escape, and None while it is open. As in the panel there is something by groups only
/// where there are `groups`.
pub fn window(ctx: &Context, draft: &mut LeftPanel, groups: bool, geom: &mut Geom) -> Option<bool> {
    let mut answer = None;
    let modal = carbon::modal(ctx, "left panel settings", MODAL_W, |ui| {
        carbon::modal_body(ui, tr!("chrome-left-panel"), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // In a low window they are scrolled, for the buttons to be in it.
            let most = ui.ctx().content_rect().height() - AROUND;
            let area = egui::ScrollArea::vertical().max_height(most).auto_shrink([false, true]);
            area.show(ui, |ui| parts(ui, draft, groups, geom));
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

fn parts(ui: &mut Ui, draft: &mut LeftPanel, groups: bool, geom: &mut Geom) {
    let LeftPanel { open_files, by } = draft;
    let drawn = &mut geom.arrange;
    carbon::helper(ui, tr!("options-left-says"));
    ui.add_space(PART_GAP);
    let files = carbon::checkbox(ui, open_files, tr!("options-left-files"));
    geom.open_files = files.rect;
    files.hint(tr!("options-left-files.hint"));
    ui.add_space(PART_GAP);

    ui.label(carbon::key(ui, tr!("options-left-sort")));
    ui.add_space(GAP);
    let [sort, tabs] = arrange::fields(ui, ui.available_width() - GAP, groups);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        arrange::sort(ui, by, groups, sort, drawn);
        arrange::tabs(ui, by, groups, tabs, drawn);
    });
    if by.sort == By::Custom {
        ui.add_space(GAP);
        arrange::levels(ui, Which::Sort, &mut by.sort_custom, groups, drawn);
    }
    ui.add_space(PART_GAP);

    ui.label(carbon::key(ui, tr!("options-left-view")));
    arrange::views(ui, by, groups, drawn);
    if by.view == By::Custom {
        ui.add_space(GAP);
        arrange::levels(ui, Which::View, &mut by.view_custom, groups, drawn);
    }
    ui.add_space(PART_GAP);

    ui.label(carbon::key(ui, tr!("tree-color"))).hint(tr!("tree-color.hint"));
    ui.add_space(GAP);
    arrange::levels(ui, Which::Color, &mut by.color, groups, drawn);
    ui.add_space(GAP);
}
