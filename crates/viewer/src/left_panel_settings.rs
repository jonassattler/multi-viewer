//! Options ▸ Channel Browser: whether the open files have a list of their own there, and how the
//! channels are arranged at the start. Each is set by the same controls as in the panel itself
//! ([`arrange`]), which has it once it is applied, and under its heading is what it does: here somebody
//! may see it for the first time.

use egui::text::{LayoutJob, TextFormat};
use egui::{vec2, Context, Rect, RichText, Ui};

use crate::carbon;
use crate::channels::{list, Arranged, By, Dimension};
use crate::settings::LeftPanel;
use crate::tr;
use crate::tree;
use crate::tree::arrange::{self, Which};

/// Where the dialog drew its widgets last frame, for the tests to click on.
#[derive(Clone, Debug)]
pub struct Geom {
    pub rect: Rect,
    pub open_files: Rect,
    pub arrange: arrange::Drawn,
    /// What the example has: its folders, and the row of the channel in them.
    pub example: Vec<String>,
    pub discard: Rect,
    pub apply: Rect,
}

impl Default for Geom {
    fn default() -> Geom {
        let (none, arrange) = (Rect::NOTHING, arrange::Drawn::default());
        let example = Vec::new();
        Geom { rect: none, open_files: none, arrange, example, discard: none, apply: none }
    }
}

const MODAL_W: f32 = 720.0;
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
            // All of it at once: it would be given more room with every frame, and the dialog grow.
            let area = area.min_scrolled_height(most);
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

/// What a part is about, and under it what it does.
fn heading(ui: &mut Ui, name: &str, says: &str) {
    ui.label(RichText::new(name).font(carbon::semibold(carbon::BODY)));
    carbon::helper(ui, says);
    ui.add_space(GAP);
}

fn parts(ui: &mut Ui, draft: &mut LeftPanel, groups: bool, geom: &mut Geom) {
    let LeftPanel { open_files, by } = draft;
    let drawn = &mut geom.arrange;
    carbon::helper(ui, tr!("options-left-says"));
    carbon::helper(ui, tr!("options-left-blocks"));
    if !groups {
        carbon::helper(ui, tr!("options-left-no-groups"));
    }
    ui.add_space(PART_GAP);

    let wide = (ui.available_width() - PART_GAP) / 2.0;
    let half = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
        let down = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(vec2(wide, 0.0), down, |ui| {
            ui.set_width(wide);
            add(ui);
        });
    };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = PART_GAP;
        half(ui, &mut |ui| {
            heading(ui, tr!("tree-open"), tr!("options-left-files.hint"));
            geom.open_files = carbon::checkbox(ui, open_files, tr!("options-left-files")).rect;
        });
        // At the top, to be seen from the start and while the view and the label are set.
        half(ui, &mut |ui| {
            heading(ui, tr!("options-left-example"), tr!("options-left-example.hint"));
            geom.example = example(ui, &by.there(groups), groups);
        });
    });
    ui.add_space(PART_GAP);

    // Beside one another, as in the panel.
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = PART_GAP;
        half(ui, &mut |ui| {
            heading(ui, tr!("options-left-sort"), tr!("options-left-sort.hint"));
            arrange::sort(ui, by, groups, wide, drawn);
            if by.sort == By::Custom {
                ui.add_space(GAP);
                arrange::levels(ui, Which::Sort, &mut by.sort_custom, groups, drawn);
            }
        });
        half(ui, &mut |ui| {
            heading(ui, tr!("options-left-tabs"), tr!("options-left-tabs.hint"));
            arrange::tabs(ui, by, groups, wide, drawn);
        });
    });
    ui.add_space(PART_GAP);

    heading(ui, tr!("options-left-view"), tr!("options-left-view.hint"));
    arrange::views(ui, by, groups, drawn);
    if by.view == By::Custom {
        ui.add_space(GAP);
        arrange::levels(ui, Which::View, &mut by.view_custom, groups, drawn);
    }
    ui.add_space(PART_GAP);

    heading(ui, tr!("options-left-color"), tr!("options-left-color.hint"));
    arrange::levels(ui, Which::Color, &mut by.color, groups, drawn);
    ui.add_space(PART_GAP);

    heading(ui, tr!("options-left-label"), tr!("options-left-label.hint"));
    arrange::levels(ui, Which::Label, &mut by.label, groups, drawn);
    ui.add_space(GAP);
}

/// A channel as it would be in the list, in its folders, where there is more than one file; what it says
/// from the outermost folder on.
fn example(ui: &mut Ui, by: &Arranged, groups: bool) -> Vec<String> {
    let t = carbon::of(ui);
    let called = |of: &Dimension| match of {
        Dimension::Channel => "speed",
        Dimension::File => "test_drive.h5",
        Dimension::Group => "run_1",
        Dimension::Unit => "km/h",
    };
    let chosen = by.groups();
    let nested = groups && (list::of_own_groups(&chosen) || chosen == [Dimension::File]);
    let folders = list::above(by, nested);
    let folders: Vec<_> = folders.iter().map(|folder| (*folder, called(folder))).collect();

    let said = list::label(by, 2, nested).said(|_| true);
    let mut job = LayoutJob::default();
    for (i, part) in said.iter().enumerate() {
        let size = if *part == Dimension::Unit { carbon::LABEL } else { carbon::BODY };
        let ink = if i == 0 { t.text_primary } else { t.text_secondary };
        // A unit is apart from what is beside it, and a dot is between all others.
        let dot = i > 0 && !said[i - 1..=i].contains(&Dimension::Unit);
        if dot {
            job.append(" · ", 0.0, TextFormat::simple(carbon::sans(carbon::BODY), ink));
        }
        let gap = if i == 0 || dot { 0.0 } else { GAP };
        job.append(called(part), gap, TextFormat::simple(carbon::sans(size), ink));
    }
    let row = said.iter().map(called).collect::<Vec<_>>().join(" · ");
    tree::sample(ui, &folders, job);
    folders.iter().map(|(_, name)| (*name).to_owned()).chain([row]).collect()
}
