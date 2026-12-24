//! What stands over a plot or a group of them in every pane: the chips of its series, its buttons,
//! and the menus of both, which a right click on the plot opens too.

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, Vec2,
};

use crate::ai::pane::{ASK_AI, ASK_AI_HINT};
use crate::analysis::layout::is_here;
use crate::analysis::{arrange, Act};
use crate::app::{Action, App, LineColour, Selection};
use crate::carbon::{self, Dropdown, Hint, Icon};
use crate::chrome;
use crate::colourmap::{self, Swatch};
use crate::figure::{Pin, RowRects, SELECTS};
use crate::files::SeriesKey;
use crate::layout::{Dragged, GroupMode, Item, ItemId};
use crate::names::{FilePart, Name, Named};
use crate::post;
use crate::style::{self};
use crate::tab::Tab;

/// A plot, group or series being dragged.
#[derive(Clone, Debug)]
pub struct Drag {
    pub what: Dragged,
    pub label: Name,
    pub colour: Option<Swatch>,
}

/// The buttons at its right, and what is between them: the options are apart from the two
/// that take the plot away, and those from one another, so that none is hit for another.
pub(crate) const BUTTON_W: f32 = 24.0;

pub(crate) const BUTTON_GAP: f32 = 8.0;

pub(crate) const BUTTONS_APART: f32 = 20.0;

/// The button that is the end of a group's chip, its icon in the middle of it.
pub(crate) const DETACH_W: f32 = 26.0;

/// A bar that something is dragged by: once the pointer moved, and not by a mere press, which would
/// drop it right where it is, and that can be beside another. What stands on it is drawn after it.
pub(crate) fn grip(ui: &Ui, bar: Rect, id: Id) -> Response {
    ui.interact(bar, id, Sense::CLICK | Sense::DRAG).on_hover_cursor(CursorIcon::Grab)
}

/// Keep what is in `rect` on such a bar from dragging it: a button takes clicks alone, and the bar
/// under it would take the rest of what a hand does there, and give it its cursor. Before those.
pub(crate) fn not_dragged(ui: &Ui, rect: Rect, id: Id) {
    ui.interact(rect, id.with("not dragged"), Sense::CLICK | Sense::DRAG);
}

/// A plot or group as drawn.
#[derive(Clone, Debug)]
pub struct ItemRects {
    pub id: ItemId,
    /// All of it: its header, its figures and its handle.
    pub rect: Rect,
    pub header: Rect,
    /// The button that puts its series on the map, where there is one; that of its Export menu, the
    /// ⚙ that opens its Plot Options, and the buttons that minimise and remove it.
    pub map: Option<Rect>,
    pub export: Rect,
    pub options: Rect,
    pub collapse: Rect,
    pub close: Rect,
    pub handle: Rect,
    /// The chip of each series named in the header, and the sign on it of one that is on the map.
    pub chips: Vec<(SeriesKey, Rect)>,
    pub on_map: Vec<(SeriesKey, Rect)>,
    /// The icon on a group's chip that takes its plot out of the group.
    pub detach: Vec<(SeriesKey, Rect)>,
    pub rows: Vec<RowRects>,
    /// What is outlined of it in the colour of a path on the map.
    pub outlines: Vec<(Rect, Color32)>,
    /// How a group's y axes are, and where they are its own its x axes.
    pub mode: Option<Rect>,
}

impl ItemRects {
    /// One that is there, with nothing drawn of it yet.
    pub fn new(
        id: ItemId,
        rect: Rect,
        header: Rect,
        handle: Rect,
        rows: Vec<RowRects>,
    ) -> ItemRects {
        ItemRects {
            id,
            rect,
            header,
            map: None,
            export: Rect::NOTHING,
            options: Rect::NOTHING,
            collapse: Rect::NOTHING,
            close: Rect::NOTHING,
            handle,
            chips: Vec::new(),
            on_map: Vec::new(),
            detach: Vec::new(),
            rows,
            outlines: Vec::new(),
            mode: None,
        }
    }
}

/// A button of an item's header that opens a menu, on a ground of its own while that is open.
pub(crate) fn menu_button(ui: &Ui, rect: Rect, id: Id, icon: Icon, hint: &str) -> egui::Response {
    let response = ui.interact(rect, id, Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    if open {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, carbon::of(ui).layer_selected_01);
    }
    carbon::paint_icon_button(ui, rect, &response, icon);
    response.hint(hint)
}

/// The export icon left of an item's options: what makes a picture of it.
pub(crate) fn export_button(
    ui: &Ui,
    item: &Item,
    rect: Rect,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    let hint = if item.is_group() {
        "Export the group: copy it, or save it as a picture"
    } else {
        "Export the plot: copy it, or save it as a picture"
    };
    let id = Id::unique(("plot export", item.id));
    let response = menu_button(ui, rect, id, Icon::Export, hint);
    let copy = format!("Copy it as it is shown. {} does too, over a plot", copy_keys(ui));
    carbon::menu(&response).show(|ui| {
        let items = [
            ("Copy Plot", copy.as_str(), Action::CopyPlot(item.id)),
            (
                "Save Plot",
                "Save it as it is shown: PNG, JPG, SVG or PDF",
                Action::SavePlot(item.id),
            ),
            ("Export Plot", "Set its size, title, legend and theme first", Action::Export(item.id)),
        ];
        for (name, hint, action) in items {
            let item = carbon::menu_item(ui, name);
            seen.push((name.to_owned(), item.rect));
            if item.hint(hint).clicked() {
                acts.push(action);
                ui.close();
            }
        }
    });
}

/// The button left of that for the export, in the colour of the path its series were recorded on:
/// it puts them on the map, those that are not there yet, or else takes them off it again. Nothing
/// where there is no map to see. Whether there is one.
pub(crate) fn map_button(
    ui: &mut Ui,
    app: &App,
    item: &Item,
    rect: Rect,
    acts: &mut Vec<Action>,
) -> bool {
    if app.tab != Tab::Geospatial {
        return false;
    }
    let t = carbon::of(ui);
    let paths = app.paths_of(&item.members);
    let off: Vec<SeriesKey> =
        item.members.iter().copied().filter(|&key| !app.geo.on_map().contains(&key)).collect();
    let is = off.is_empty();
    let id = Id::unique(("plot on map", item.id));
    let response = ui.interact(rect, id, Sense::click());
    let p = ui.painter();
    let fill = match (is, response.hovered()) {
        (true, true) => t.layer_selected_hover_01,
        (true, false) => t.layer_selected_01,
        (false, true) => t.background_hover,
        (false, false) => Color32::TRANSPARENT,
    };
    p.rect_filled(rect, CornerRadius::ZERO, fill);
    // A group can have some of each: it is that of the first then, as its outline begins with.
    let colour = paths.first().map(|path| app.geo.colour(path, app.dark));
    let icon = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    carbon::paint_icon(p, icon, Icon::Map, colour.unwrap_or(t.icon_secondary));
    if response.has_focus() {
        let line = Stroke::new(2.0, t.focus);
        p.rect_stroke(rect, CornerRadius::ZERO, line, StrokeKind::Inside);
    }
    if response.clicked() {
        match is {
            true => acts.extend(item.members.iter().map(|&key| Action::TakeOffMap(key))),
            false => acts.push(Action::AddToMap(off)),
        }
    }
    let hint = match (is, item.is_group(), paths.is_empty()) {
        (true, false, _) => "It is on the map beside its path. Take it off the map",
        (true, true, _) => "They are on the map beside their paths. Take them off the map",
        (false, _, true) => "Add it to the map, which asks for its position",
        (false, false, _) => "Add it to the map, beside its path",
        (false, true, _) => "Add all of them to the map, beside their paths",
    };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, is, "On the map"));
    response.hint(hint);
    true
}

/// A colour if it can be told from what is under it, and the other one if not.
pub(crate) fn seen_on(colour: Color32, ground: Color32, or: Color32) -> Color32 {
    const LEAST: f32 = 2.0;
    if colourmap::contrast(colour, ground) >= LEAST {
        colour
    } else {
        or
    }
}

/// The keys that copy, as the system writes them.
pub(crate) fn copy_keys(ui: &Ui) -> String {
    let copy = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::C);
    ui.ctx().format_shortcut(&copy)
}

/// The settings icon left of an item's close button: its Plot Options. A plot's are its
/// own; a group's list its plots, each with its own.
pub(crate) fn options_button(
    ui: &mut Ui,
    app: &App,
    item: &Item,
    rect: Rect,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    let hint = if item.is_group() {
        "Plot Options of the plots in this group: their colors, marks, and the line"
    } else {
        "Plot Options: the color, marks, and the line"
    };
    let id = Id::unique(("plot options", item.id));
    let response = menu_button(ui, rect, id, Icon::Settings, hint);
    carbon::menu(&response).show(|ui| {
        if let [key] = item.members[..] {
            plot_options(ui, app, key, acts, seen);
        } else {
            group_options(ui, app, &item.members, acts, seen);
        }
        if is_here(item.id) {
            carbon::menu_divider(ui);
            axes_options(ui, app, item, acts, seen);
        }
    });
}

/// How the axes of a plot or a group in the Analysis tab are: linear or logarithmic.
fn axes_options(
    ui: &mut Ui,
    app: &App,
    item: &Item,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    let logs = app.logs_of(item);
    for (axis, name) in ["X Axis", "Y Axis"].into_iter().enumerate() {
        let of = carbon::submenu(ui, name, None, |ui| {
            for (log, scale) in [(false, "Linear"), (true, "Logarithmic")] {
                let is = logs[axis] == log;
                let row = carbon::menu_radio(ui, scale, is);
                seen.push((format!("{name}: {scale}"), row.rect));
                if row.clicked() && !is {
                    acts.push(Action::Page(Act::Log(item.id, axis, log)));
                }
            }
        });
        seen.push((name.to_owned(), of.rect));
    }
}

/// One series' Plot Options: its colour, then how its line and its samples are drawn. Where the
/// items of the colour are goes into `seen`.
pub fn plot_options(
    ui: &mut Ui,
    app: &App,
    key: SeriesKey,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut note = |text: &str, rect: Rect| seen.push((text.to_owned(), rect));
    let other = carbon::menu_item(ui, "Different Color");
    note("Different Color", other.rect);
    if other.hint("The next of the palette's colors that no other plot has").clicked() {
        acts.push(Action::OtherColour(key));
    }
    let now = app.colour_of(key);
    let choose = carbon::submenu(ui, "Choose Color", None, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let choices = app.colour_choices();
        let custom = now.filter(|c| choices.iter().all(|(.., of)| of != c));
        let mut picker = None;
        let own = carbon::submenu(ui, "Custom", custom.map(Swatch::One), |ui| {
            carbon::in_menu(ui, |ui| {
                let mut colour = now.unwrap_or(ui.visuals().text_color());
                let opaque = egui::color_picker::Alpha::Opaque;
                // As wide as the numbers over it.
                ui.spacing_mut().slider_width = 200.0;
                if egui::color_picker::color_picker_color32(ui, &mut colour, opaque) {
                    acts.push(Action::SetColour(key, LineColour::Custom(colour)));
                }
                picker = Some(ui.min_rect());
            });
        });
        note("Custom", own.rect);
        if let Some(r) = picker {
            note("Custom color", r);
        }
        carbon::menu_divider(ui);
        for (name, choice, colour) in choices {
            let item = carbon::menu_colour(ui, &name, colour, now == Some(colour));
            note(&name, item.rect);
            if item.clicked() {
                acts.push(Action::SetColour(key, choice));
            }
        }
    });
    note("Choose Color", choose.rect);
    let mapped = carbon::submenu(ui, "Color Map", None, |ui| {
        colourmap::menu(ui, app, key, true, acts, seen);
    });
    seen.push(("Color Map".to_owned(), mapped.rect));
    carbon::menu_divider(ui);
    if let Some(s) = style::options_menu(ui, app.style(key), app.default_style(key)) {
        acts.push(Action::SetStyle(key, s));
    }
}

/// The Plot Options of several series: a list of them, each opening its own.
pub(crate) fn group_options(
    ui: &mut Ui,
    app: &App,
    members: &[SeriesKey],
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, "Plots in This Group")));
    for &key in members {
        let name = in_menu(ui, &app.label(key));
        carbon::submenu(ui, name, app.swatch(key), |ui| plot_options(ui, app, key, acts, seen));
    }
}

/// A name as an item of a menu is set.
pub(crate) fn in_menu(ui: &Ui, name: &Name) -> egui::text::LayoutJob {
    let font = egui::TextStyle::Button.resolve(ui.style());
    name.job_on(&font, Color32::PLACEHOLDER, carbon::of(ui).layer_01)
}

/// What a plot's menu can do with the cursors that stay: the sample that was clicked on, if one
/// was, and whether there are any in the plot.
#[derive(Clone, Copy)]
pub(crate) struct Pins {
    pub pointed: Option<Pin>,
    pub any: bool,
}

/// The menu a right click on a plot or its chip opens: its Plot Settings, and the scripts that
/// make another series of one of its; on a plot, the cursors that stay, `pins`. Where its items
/// are goes into `seen`.
pub(crate) fn plot_menu(
    response: &egui::Response,
    app: &App,
    members: &[SeriesKey],
    pins: Option<Pins>,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    carbon::context_menu(response).show(|ui| {
        let settings = carbon::submenu(ui, "Plot Settings", None, |ui| match members {
            [key] => plot_options(ui, app, *key, acts, seen),
            _ => group_options(ui, app, members, acts, seen),
        });
        seen.push(("Plot Settings".to_owned(), settings.rect));
        let scripts = carbon::submenu(ui, "Post Processing", None, |ui| {
            // Python is started, or the folder looked at, once the menu is opened.
            let id = Id::unique("scripts of a plot asked for");
            let now = ui.ctx().cumulative_frame_nr();
            let before = ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default(id), now));
            if before + 1 < now {
                acts.push(Action::WantScripts);
            }
            if let [key] = *members {
                seen.extend(post::ui::script_menu(ui, app, key.into(), None, acts).items);
                return;
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, "Plots in This Group")));
            for &key in members {
                let name = app.label(key);
                let item = in_menu(ui, &name);
                let of = carbon::submenu(ui, item, app.swatch(key), |ui| {
                    seen.extend(post::ui::script_menu(ui, app, key.into(), None, acts).items);
                });
                seen.push((name.to_string(), of.rect));
            }
        });
        seen.push(("Post Processing".to_owned(), scripts.rect));
        let ask = carbon::menu_item(ui, ASK_AI);
        seen.push((ASK_AI.to_owned(), ask.rect));
        if ask.hint(ASK_AI_HINT).clicked() {
            acts.push(Action::AskAi(members.iter().map(|&key| key.into()).collect()));
            ui.close();
        }
        if let Some(Pins { pointed, any }) = pins {
            let there = pointed.is_some();
            let pin = ui.add_enabled_ui(there, |ui| carbon::menu_item(ui, "Pin Cursor")).inner;
            seen.push(("Pin Cursor".to_owned(), pin.rect));
            let hint = "Keep the cursor on this sample, with its time and its value. With Multi \
                        Cursor on, in every plot";
            let pin = pin.hint(hint).hint_disabled("There is no sample where you clicked");
            if let Some(pointed) = pointed.filter(|_| pin.clicked()) {
                acts.push(Action::Pin(pointed));
                ui.close();
            }
            let remove =
                ui.add_enabled_ui(any, |ui| carbon::menu_item(ui, "Remove Pinned Cursors")).inner;
            seen.push(("Remove Pinned Cursors".to_owned(), remove.rect));
            if remove.hint_disabled("None is pinned in this plot").clicked() {
                acts.push(Action::Unpin(members.to_vec()));
                ui.close();
            }
        }
        // One plot: what its group's chip has no button for.
        if let [key] = *members {
            let remove = carbon::menu_item(ui, "Remove Plot");
            seen.push(("Remove Plot".to_owned(), remove.rect));
            if remove.clicked() {
                acts.push(Action::Unplot(key));
                ui.close();
            }
        }
    });
}

/// What of a plot or a group is outlined to say which path on the map it belongs to, where there
/// are several: all of it, if it is of one path, else what of it is of one.
pub(crate) fn outlines(app: &App, item: &Item, it: &ItemRects) -> Vec<(Rect, Color32)> {
    if app.tab != Tab::Geospatial || app.geo.shown().len() < 2 {
        return Vec::new();
    }
    let dark = app.dark;
    let colour = |key: SeriesKey| app.path_of(key).map(|p| app.geo.colour(&p, dark));
    match app.paths_of(&item.members)[..] {
        [] => Vec::new(),
        [ref path] => vec![(it.rect, app.geo.colour(path, dark))],
        _ => {
            let chips = it.chips.iter().filter_map(|&(key, r)| Some((r, colour(key)?)));
            let apart = it.rows.iter().filter_map(|r| Some((r.column, colour(r.id.member?)?)));
            chips.chain(apart).collect()
        }
    }
}

/// An item's header: a tag for each series, a group's way of drawing them, its Plot
/// Options and the button that removes it.
pub(crate) fn header(
    held: &mut Held<'_>,
    ui: &mut Ui,
    app: &App,
    item: &Item,
    it: &mut ItemRects,
    acts: &mut Vec<Action>,
) {
    let header = it.header;
    let here = is_here(item.id);
    // What an AI had a part in is lit in its bar, and not on the plot, whose colours are the data's.
    if !item.members.is_empty() && item.members.iter().all(|key| app.is_by_ai(key.file)) {
        let t = carbon::of(ui);
        carbon::ai_row(ui.painter(), t, header, t.ai_aura_start_sm);
    }
    if item.collapsed || here {
        // Its figures are gone, and the grip beside them with them: the header is it. In the
        // Analysis tab it is always, as the plots need the width.
        if grip(ui, header, Id::unique(("header", item.id))).drag_started() {
            held.drag_item(app, item);
        }
    }
    // From the right: remove, minimise, and, apart from them, the options and the export.
    let button = |right: f32| {
        Rect::from_center_size(
            Pos2::new(right - BUTTON_W / 2.0, header.center().y),
            Vec2::splat(BUTTON_W),
        )
    };
    let close = button(header.right());
    let collapse = if here { Rect::NOTHING } else { button(close.left() - BUTTON_GAP) };
    let options = button(if here { close } else { collapse }.left() - BUTTONS_APART);
    let export = button(options.left() - BUTTON_GAP);
    let map = button(export.left() - BUTTON_GAP);
    let first = if app.tab == Tab::Geospatial { map } else { export };
    not_dragged(ui, header.with_min_x(first.left()), Id::unique(("buttons of", item.id)));
    let group = item.is_group();
    let hint = if group { "Remove the group and its plots" } else { "Remove the plot" };
    let x = chrome::close_button(ui, close, Id::unique(("remove item", item.id)), hint);
    if x.clicked() {
        acts.push(if group {
            Action::RemoveItem(item.id)
        } else {
            Action::Unplot(item.members[0])
        });
    }
    let minimised = match (item.collapsed, group) {
        (false, false) => (Icon::Subtract, "Minimize: only this line of the plot stays"),
        (false, true) => (Icon::Subtract, "Minimize: only this line of the group stays"),
        (true, false) => (Icon::Maximize, "Show the plot again"),
        (true, true) => (Icon::Maximize, "Show the group's plots again"),
    };
    let id = Id::unique(("collapse item", item.id));
    if let Some((icon, hint)) = Some(minimised).filter(|_| !here) {
        if carbon::icon_button_at(ui, collapse, id, icon).hint(hint).clicked() {
            acts.push(Action::SetCollapsed(item.id, !item.collapsed));
        }
    }
    options_button(ui, app, item, options, acts, held.menu);
    export_button(ui, item, export, acts, held.menu);
    (it.export, it.options, it.collapse, it.close) = (export, options, collapse, close);
    it.map = map_button(ui, app, item, map, acts).then_some(map);
    let right = it.map.unwrap_or(export).left() - 8.0;
    if group {
        // The way the group is drawn, at the right of its chips: Carbon's inline dropdown, as wide as
        // the longest of what it can be at.
        const PAD: f32 = 8.0;
        let words = right - header.left() - arrange::width(ui, true)
            >= 60.0 + 90.0 * item.members.len().min(2) as f32;
        let width = match here {
            true => arrange::width(ui, words),
            false => {
                let widths = GroupMode::ALL.iter();
                let widths =
                    widths.map(|m| Dropdown::inline_width(ui, m.label(), PAD, carbon::LABEL));
                widths.fold(0.0, f32::max)
            }
        };
        let least = header.left() + 60.0;
        let end = chips(held, ui, app, item, it, (right - width - 8.0).max(least), acts);
        let combo = Rect::from_center_size(
            Pos2::new(end + 8.0 + width / 2.0, header.center().y),
            Vec2::new(width, BUTTON_W),
        );
        not_dragged(ui, combo, Id::unique(("mode of", item.id)));
        it.mode = Some(combo);
        if here {
            let picked = arrange::field(ui, app, item, combo, words, held.menu);
            acts.extend(picked.map(|of| Action::Page(Act::Arrange(item.id, of))));
            return;
        }
        let mut cui = ui.new_child(UiBuilder::new().max_rect(combo).id_salt(("mode", item.id)));
        let mut mode = item.mode;
        let shown = Dropdown::new(("mode", item.id), mode.label())
            .inline()
            .width(width)
            .height(BUTTON_W)
            .pad(PAD)
            .font(carbon::LABEL)
            .show(&mut cui, |ui| {
                for m in GroupMode::ALL {
                    let option = carbon::option(ui, &mut mode, m, m.label());
                    held.menu.push((m.label().to_owned(), option.rect));
                    option.hint(m.hint());
                }
            });
        shown.hint(item.mode.hint());
        if mode != item.mode {
            acts.push(Action::SetMode(item.id, mode));
        }
    } else {
        let end = chips(held, ui, app, item, it, right, acts);
        // After the chip: where the series comes from, if the chip does not say it.
        let key = item.members[0];
        let mut rest = match app.settings.legend.file {
            FilePart::None => Name::plain("· ").and(&app.file_name(app.root(key.file))),
            FilePart::Name | FilePart::Alias => Name::default(),
        };
        if !app.transform(key).is_identity() {
            rest = rest.with("  (transformed)");
        }
        let room = right - end - 8.0;
        if room > 20.0 {
            let font = carbon::sans(carbon::LABEL);
            let ink = carbon::of(ui).text_secondary;
            let shown = rest.fitted(ui.ctx(), &font, room).job(&font, ink);
            let galley = ui.fonts_mut(|f| f.layout_job(shown));
            let cy = header.center().y;
            carbon::paint_centred(ui.painter(), end + 8.0, cy, galley, carbon::LABEL, ink);
        }
    }
}

/// Between two chips, and what one is not made narrower than.
const CHIP_GAP: f32 = 4.0;
const LEAST_CHIP: f32 = 90.0;

/// The chips of an item's series from the header's left, up to `right`: Carbon's tags,
/// the selected one inverted. Drag one to move it (a plot alone, or out of its group),
/// click it to select its series. A group's end in an icon that takes the plot out of the
/// group: a button of its own, with a pointer and a colour of its own. Where the last one
/// ends.
fn chips(
    held: &mut Held<'_>,
    ui: &mut Ui,
    app: &App,
    item: &Item,
    it: &mut ItemRects,
    right: f32,
    acts: &mut Vec<Action>,
) -> f32 {
    let t = carbon::of(ui);
    let font = carbon::sans(carbon::LABEL);
    let row = it.header;
    let mut x = row.left() + 4.0;
    let n = item.members.len();
    let group = item.is_group();
    // What is in one besides its name: the grip, what it is on the map by while there is one to be
    // seen, the colour, a warning, and the end, which is the button or the tag's padding.
    let end_w = if group { 4.0 + DETACH_W } else { 10.0 };
    let sign_w = |key| if app.mapped_path(key).is_some() { 12.0 + 4.0 } else { 0.0 };
    let unclear = |key: SeriesKey| {
        let base = app.info(key).map(|info| info.time_base);
        let base = app.dataset(key.file).zip(base).and_then(|(d, base)| d.time_base(base));
        base.is_some_and(|t| t.confidence.needs_attention())
    };
    let warn_w = |key| if unclear(key) { 4.0 + 12.0 } else { 0.0 };
    let fixed = |key| 6.0 + 12.0 + 4.0 + sign_w(key) + 8.0 + 6.0 + end_w + warn_w(key);
    // Room for "+N" when not all fit. One that needs less than its part leaves it to the others.
    let more_w = if n > 1 { 30.0 } else { 0.0 };
    let room = right - x - CHIP_GAP * n.saturating_sub(1) as f32;
    let max_w = if n as f32 * LEAST_CHIP < room {
        let need = |&key: &SeriesKey| app.legend(key).width(ui.ctx(), &font) + fixed(key);
        part_of(item.members.iter().map(need).collect(), room).clamp(LEAST_CHIP, 320.0)
    } else {
        LEAST_CHIP
    };
    let made = |key: SeriesKey| {
        let d = app.result(key.file)?;
        let alias = app.aliases.of(Named::Series(key)).map(Name::alias);
        Some(alias.unwrap_or_else(|| Name::plain(&d.name)).made(d.kind))
    };
    for (index, &key) in item.members.iter().enumerate() {
        if app.info(key).is_none() {
            continue;
        }
        let on_map = app.mapped_path(key);
        let (name, whole) = (app.legend(key), app.label(key));
        let (sign_w, fixed, unclear) = (sign_w(key), fixed(key), unclear(key));
        let room = (max_w - fixed).max(24.0);
        let mut shown = name.fitted(ui.ctx(), &font, room);
        // Cut to so little, what was made of one series would all be called the same: what made it
        // says more then than what it was made of, unless that has made others here as well.
        if let Some(by) = made(key).filter(|_| shown.to_string() != name.to_string()) {
            let mut others = item.members.iter().filter(|&&other| other != key);
            if !others.any(|&other| made(other).is_some_and(|m| m.to_string() == by.to_string())) {
                shown = by.fitted(ui.ctx(), &font, room);
            }
        }
        let w = shown.width(ui.ctx(), &font) + fixed;
        let last = index + 1 == n;
        if x + w > right - if last { 0.0 } else { more_w } {
            let hidden: Vec<Name> = item.members[index..].iter().map(|&k| app.label(k)).collect();
            let r = Rect::from_min_size(
                Pos2::new(x, row.top() + 2.0),
                Vec2::new(more_w, row.height() - 4.0),
            );
            ui.painter().text(
                r.left_center(),
                Align2::LEFT_CENTER,
                format!("+{}", hidden.len()),
                carbon::mono(carbon::LABEL),
                t.text_secondary,
            );
            ui.interact(r, Id::unique(("more chips", item.id)), Sense::hover())
                .hint(Name::joined(&hidden, "\n"));
            return r.right();
        }
        let chip =
            Rect::from_min_size(Pos2::new(x, row.top() + 2.0), Vec2::new(w, row.height() - 4.0));
        x += w + CHIP_GAP;
        let response =
            ui.interact(chip, Id::unique(("chip", item.id, key)), Sense::click_and_drag());
        let selected = app.selection == Selection::Series(key);
        // The button at its end, over the chip: it takes presses, drags too, for itself,
        // so that a hand that moves a little while it clicks does not drag the chip.
        let detach = group.then(|| {
            let r = chip.with_min_x(chip.right() - DETACH_W);
            ui.interact(r, Id::unique(("detach", item.id, key)), Sense::click_and_drag())
        });
        let on_button = detach.as_ref().is_some_and(|d| d.hovered() || d.dragged());
        let hot = (response.hovered() || response.dragged()) && !on_button;
        let (fill, ink) = if selected {
            (t.layer_selected_inverse, t.text_inverse)
        } else {
            (if hot { t.tag_gray.hover } else { t.tag_gray.background }, t.tag_gray.text)
        };
        carbon::paint_tag(ui.painter(), chip, fill);
        // What a script made is in the colour of that, on this ground.
        let galley = ui.fonts_mut(|f| f.layout_job(shown.job_on(&font, ink, fill)));
        // grip, colour, name, warning, close
        let cy = chip.center().y;
        let grip =
            Rect::from_center_size(Pos2::new(chip.left() + 6.0 + 6.0, cy), Vec2::splat(12.0));
        carbon::paint_icon(ui.painter(), grip, Icon::Draggable, ink.gamma_multiply(0.75));
        if let Some(path) = on_map {
            let at = Pos2::new(grip.right() + 4.0 + 6.0, cy);
            let at = Rect::from_center_size(at, Vec2::splat(12.0));
            let colour = app.geo.colour(&path, app.dark);
            carbon::paint_icon(ui.painter(), at, Icon::Map, seen_on(colour, fill, ink));
            it.on_map.push((key, at));
        }
        let dot = grip.right() + 4.0 + sign_w;
        if let Some(swatch) = app.swatch(key) {
            swatch.dot(ui.painter(), Pos2::new(dot + 4.0, cy), 4.0);
        }
        let text_x = dot + 8.0 + 6.0;
        let name_w = galley.size().x;
        carbon::paint_centred(ui.painter(), text_x, cy, galley, carbon::LABEL, ink);
        // The times it is of, where that is not all there is.
        let made = app.result(key.file).filter(|d| d.window().is_some());
        let made = made.map(|d| format!("\n{}", d.caption(app.settings.only_seconds)));
        let mut hint = whole.clone().with(&made.unwrap_or_default()).with(
            "\nClick to transform it or see its details; right click for its Plot \
             Settings and Post Processing",
        );
        if unclear {
            let at = Pos2::new(text_x + name_w + 4.0 + 6.0, cy);
            carbon::paint_warning(ui.painter(), Rect::from_center_size(at, Vec2::splat(12.0)), t);
            hint = hint.with("\nIts time is unclear: select it to check or set it");
        }
        if response.clicked() && !on_button {
            acts.push(Action::Select(Selection::Series(key)));
        }
        if response.drag_started() {
            let what = if item.is_group() {
                Dragged::Member(item.id, key)
            } else {
                Dragged::Item(item.id)
            };
            held.start(what, name, app.swatch(key));
        }
        hint = hint.with(if group {
            "\nDrag it out of the group to plot it alone, or onto another plot"
        } else {
            "\nDrag it to move the plot, or onto another plot to group them"
        });
        plot_menu(&response, app, &[key], None, acts, held.menu);
        it.chips.push((key, chip));
        if let Some(detach) = detach {
            let t = carbon::of(ui);
            let r = detach.rect;
            let held = detach.is_pointer_button_down_on();
            let (ground, icon) = match (held, on_button) {
                (true, _) => (t.button_primary_active, t.text_on_color),
                (false, true) => (t.button_primary, t.text_on_color),
                (false, false) => (Color32::TRANSPARENT, ink),
            };
            // The chip's own end: as round as it at the right, and straight at the left.
            let round = (r.height() / 2.0).round() as u8;
            let end = CornerRadius { nw: 0, sw: 0, ne: round, se: round };
            ui.painter().rect_filled(r, end, ground);
            // A hair left of its middle, which the round end makes look right of it.
            let middle = r.center() - Vec2::new(1.0, 0.0);
            let at = Rect::from_center_size(middle, Vec2::splat(14.0));
            carbon::paint_icon(ui.painter(), at, Icon::Launch, icon);
            it.detach.push((key, r));
            if detach.clicked() {
                acts.push(Action::Detach(item.id, key));
            }
            detach.on_hover_cursor(CursorIcon::PointingHand).hint(
                Name::plain("Detach ").and(&whole).with(": a plot of its own, below the group"),
            );
        }
        if !on_button {
            response.on_hover_cursor(CursorIcon::Grab).hint(hint);
        }
    }
    x - CHIP_GAP
}

/// How wide each of some can be at the most, so that all of them have room: those that need less
/// leave the rest to the others.
fn part_of(mut needs: Vec<f32>, room: f32) -> f32 {
    needs.sort_by(f32::total_cmp);
    let (mut left, mut n) = (room, needs.len());
    for need in needs {
        if need * n as f32 > left {
            return left / n as f32;
        }
        (left, n) = (left - need, n - 1);
    }
    f32::INFINITY
}

/// What a header writes into: what begins to be dragged by it, and for the tests where the items
/// of its menus are.
pub(crate) struct Held<'a> {
    pub drag: &'a mut Option<Drag>,
    pub menu: &'a mut Vec<(String, Rect)>,
}

impl Held<'_> {
    fn start(&mut self, what: Dragged, label: Name, colour: Option<Swatch>) {
        *self.drag = Some(Drag { what, label, colour });
    }

    pub fn drag_item(&mut self, app: &App, item: &Item) {
        let (label, colour) = if item.is_group() {
            (Name::plain(format!("{} plots", item.members.len())), None)
        } else {
            let key = item.members[0];
            (app.legend(key), app.swatch(key))
        };
        self.start(Dragged::Item(item.id), label, colour);
    }
}

/// Ctrl+C with the pointer over a plot copies it, or the group it is in: unless a text is
/// written or selected somewhere, which is what is meant then.
pub(crate) fn copied(ui: &Ui, items: &[ItemRects], acts: &mut Vec<Action>) {
    let items: Vec<(ItemId, Rect)> = items.iter().map(|it| (it.id, it.rect)).collect();
    acts.extend(copied_over(ui, &items).map(Action::CopyPlot));
}

/// Which of `items` that is over, if it was pressed.
pub(crate) fn copied_over(ui: &Ui, items: &[(ItemId, Rect)]) -> Option<ItemId> {
    if !ui.is_enabled() || !ui.input(|i| i.events.contains(&egui::Event::Copy)) {
        return None;
    }
    let selected = || {
        let state = ui.ctx().plugin_opt::<egui::text_selection::LabelSelectionState>();
        state.is_some_and(|s| s.lock().has_selection())
    };
    if ui.ctx().text_edit_focused() || selected() {
        return None;
    }
    let over = ui
        .input(|i| i.pointer.latest_pos())
        .filter(|&p| ui.ctx().layer_id_at(p).is_none_or(|l| l == ui.layer_id()));
    over.and_then(|p| items.iter().find(|(_, rect)| rect.contains(p))).map(|(id, _)| *id)
}

/// `rect` as where a drag would drop what it holds.
pub(crate) fn paint_target(p: &egui::Painter, t: &carbon::Tokens, rect: Rect) {
    let fill = t.interactive.gamma_multiply(SELECTS);
    let edge = Stroke::new(2.0, t.interactive);
    p.rect(rect, CornerRadius::ZERO, fill, edge, StrokeKind::Inside);
}

/// What is dragged, as a Carbon popover by the pointer at `p`.
pub(crate) fn paint_dragged(ui: &Ui, painter: &egui::Painter, drag: &Drag, p: Pos2) {
    let t = carbon::of(ui);
    let label = drag.label.job_on(&carbon::sans(carbon::BODY), t.text_primary, t.layer_01);
    let galley = ui.fonts_mut(|f| f.layout_job(label));
    let at = p + Vec2::new(14.0, 10.0);
    let dot = if drag.colour.is_some() { 16.0 } else { 0.0 };
    let r = Rect::from_min_size(at, galley.size() + Vec2::new(24.0 + dot, 12.0));
    painter.add(ui.visuals().popup_shadow.as_shape(r, CornerRadius::ZERO));
    painter.rect_filled(r, CornerRadius::ZERO, t.layer_01);
    if let Some(swatch) = drag.colour {
        swatch.dot(painter, Pos2::new(r.left() + 16.0, r.center().y), 4.0);
    }
    painter.galley(Pos2::new(r.left() + 12.0 + dot, r.top() + 6.0), galley, t.text_primary);
}

#[cfg(test)]
mod tests {
    use super::part_of;

    #[test]
    fn what_a_chip_does_not_need_the_others_have() {
        assert_eq!(part_of(vec![100.0, 200.0], 300.0), f32::INFINITY);
        assert_eq!(part_of(vec![200.0, 200.0], 300.0), 150.0);
        assert_eq!(part_of(vec![300.0, 100.0], 300.0), 200.0);
        assert_eq!(part_of(vec![300.0, 50.0, 400.0], 250.0), 100.0);
    }
}
