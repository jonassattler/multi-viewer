//! The bar over the pages of the Analysis tab: a tab for each, which is renamed by a double click,
//! moved by dragging it, and has plots dropped on it; and at the right what is done to all plots
//! of the page that is open.

use egui::{CornerRadius, CursorIcon, Id, Key, Pos2, Rect, Sense, Ui, UiBuilder, Vec2};

use super::layout::{Holds, Page, PageId, Pages};
use super::Act;
use crate::app::{Action, App};
use crate::carbon::{self, Hint, Icon};
use crate::chrome;
use crate::pane::{BAR_H, MARGIN};
use crate::tr;

/// Around the name of a tab, and how narrow and how wide one is.
const PAD: f32 = 16.0;
const CLOSE: f32 = 20.0;
const LEAST: f32 = 88.0;
const WIDEST: f32 = 220.0;
/// What moves the tabs along where they are more than there is room for.
const CHEVRON: f32 = 20.0;

/// The items of the menus that are open, for the tests.
pub type Menu = Vec<(String, Rect)>;

/// Where it all is, for what is dropped on a tab and for the tests.
#[derive(Clone, Debug)]
pub struct Rects {
    /// Each tab as far as it is in sight, and its ×.
    pub tabs: Vec<(PageId, Rect, Rect)>,
    pub add: Rect,
    pub fit: Rect,
    pub equalize: Rect,
    /// It was asked for all that is on the page as text.
    pub as_text: bool,
    pub linked: Rect,
    pub multi: Rect,
    pub export: Rect,
    /// The field the name of a tab is written in.
    pub field: Option<Rect>,
}

impl Default for Rects {
    fn default() -> Rects {
        let no = Rect::NOTHING;
        Rects {
            tabs: Vec::new(),
            add: no,
            fit: no,
            equalize: no,
            as_text: false,
            linked: no,
            multi: no,
            export: no,
            field: None,
        }
    }
}

/// What the bar remembers from one frame to the next.
#[derive(Default)]
pub struct Bar {
    /// How far the tabs are moved to the left.
    along: f32,
    /// The page that was open, which is brought in sight when another is.
    seen: Option<PageId>,
    /// The name that is written, and whether its field has yet to take the keys.
    name: Option<(PageId, String, bool)>,
}

/// How wide a tab is: as with its name when it is open, so that none moves when another is opened.
fn width(ui: &Ui, page: &Page) -> f32 {
    let font = carbon::semibold(carbon::BODY);
    let name = ui.painter().layout_no_wrap(page.name.clone(), font, egui::Color32::WHITE);
    (name.size().x + 2.0 * PAD + CLOSE).ceil().clamp(LEAST, WIDEST)
}

impl Bar {
    /// Draw it. `held` is whether something is being dragged that can be dropped on a tab, and
    /// `tools` draws what is at the right, and says where that begins.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        app: &App,
        pages: &Pages,
        bar: Rect,
        held: bool,
        acts: &mut Vec<Action>,
        menu: &mut Vec<(String, Rect)>,
        tools: fn(&mut Ui, &App, &Page, Rect, &mut Rects, &mut Vec<Action>, &mut Menu) -> f32,
    ) -> Rects {
        carbon::head_line(ui, bar);
        let mut out = Rects::default();
        let tools = tools(ui, app, pages.active(), bar, &mut out, acts, menu);
        self.tabs(ui, pages, bar.with_max_x(tools - 8.0), held, &mut out, acts, menu);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn tabs(
        &mut self,
        ui: &mut Ui,
        pages: &Pages,
        room: Rect,
        held: bool,
        out: &mut Rects,
        acts: &mut Vec<Action>,
        menu: &mut Vec<(String, Rect)>,
    ) {
        let t = carbon::of(ui);
        let widths: Vec<f32> = pages.all.iter().map(|page| width(ui, page)).collect();
        let all: f32 = widths.iter().sum();
        let mut strip = room.with_max_x(room.right() - BAR_H);
        let hidden = all > strip.width();
        if hidden {
            strip = strip.shrink2(Vec2::new(CHEVRON, 0.0));
        }
        let most = (all - strip.width()).max(0.0);
        // The wheel over them, either way, moves them along.
        if hidden && ui.rect_contains_pointer(room) {
            let by = ui.input(|i| i.smooth_scroll_delta());
            self.along -= by.x + by.y;
        }
        let open = pages.active().id;
        if self.seen != Some(open) {
            self.seen = Some(open);
            let at = pages.all.iter().position(|page| page.id == open).unwrap_or(0);
            let left: f32 = widths[..at].iter().sum();
            // Of one that is wider than there is room for, its beginning.
            let least = (left + widths[at] - strip.width()).max(0.0).min(left);
            self.along = self.along.clamp(least, left);
        }
        if hidden {
            for (right, at) in [(false, room.left()), (true, strip.right())] {
                let rect =
                    Rect::from_min_size(Pos2::new(at, room.top()), Vec2::new(CHEVRON, BAR_H));
                let more = if right { self.along < most } else { self.along > 0.0 };
                let id = Id::unique(("tabs along", right));
                let response = ui.interact(rect, id, Sense::click());
                if more && response.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, t.background_hover);
                }
                let turn = std::f32::consts::FRAC_PI_2 * if right { -1.0 } else { 1.0 };
                let ink = if more { t.icon_primary } else { t.icon_disabled };
                carbon::paint_chevron(ui.painter(), rect.center(), turn, ink);
                if more && response.clicked() {
                    self.along += if right { 1.0 } else { -1.0 } * strip.width() * 0.75;
                }
                response.hint(if right {
                    tr!("analysis-tabs-right")
                } else {
                    tr!("analysis-tabs-left")
                });
            }
        }
        self.along = self.along.clamp(0.0, most);
        let mut cui = ui.new_child(UiBuilder::new().max_rect(strip).id_salt("analysis tabs"));
        cui.set_clip_rect(strip.expand2(Vec2::new(0.0, 1.0)).intersect(ui.clip_rect()));
        let mut left = strip.left() - self.along;
        let mut centres = Vec::with_capacity(widths.len());
        for (page, width) in pages.all.iter().zip(&widths) {
            let rect = Rect::from_min_size(Pos2::new(left, strip.top()), Vec2::new(*width, BAR_H));
            left += width;
            centres.push(rect.center().x);
            if !rect.intersects(strip) {
                continue;
            }
            let close = Rect::from_center_size(
                Pos2::new(rect.right() - 4.0 - CLOSE / 2.0, rect.center().y),
                Vec2::splat(CLOSE),
            );
            out.tabs.push((page.id, rect.intersect(strip), close));
            if self.name.as_ref().is_some_and(|(id, ..)| *id == page.id) {
                out.field = Some(rect);
                self.field(&mut cui, rect, acts);
                continue;
            }
            self.tab(&mut cui, pages, page, rect, close, held, acts, menu);
        }
        // A tab that is dragged goes past the middle of the one beside it.
        let moving = pages.all.iter().position(|page| cui.ctx().is_being_dragged(tab_id(page.id)));
        if let Some((from, p)) = moving.zip(ui.input(|i| i.pointer.latest_pos())) {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let half = |to: usize| (widths[to] - widths[from]) / 2.0;
            let to = (0..centres.len()).find(|&to| match to.cmp(&from) {
                std::cmp::Ordering::Less => p.x < centres[to] - half(to),
                std::cmp::Ordering::Equal => false,
                std::cmp::Ordering::Greater => false,
            });
            let after = (from + 1..centres.len()).rev().find(|&to| p.x > centres[to] + half(to));
            if let Some(to) = to.or(after) {
                acts.push(Action::Page(Act::Move(pages.all[from].id, to)));
            }
        }
        let at = if hidden { room.right() - BAR_H } else { left };
        out.add = Rect::from_min_size(Pos2::new(at, room.top()), Vec2::splat(BAR_H));
        let add = carbon::tool_button(ui, out.add, Id::unique("add tab"), Icon::Add, None, true);
        if add.hint(tr!("analysis-tab-new")).clicked() {
            acts.push(Action::Page(Act::Add));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tab(
        &mut self,
        ui: &mut Ui,
        pages: &Pages,
        page: &Page,
        rect: Rect,
        close: Rect,
        held: bool,
        acts: &mut Vec<Action>,
        menu: &mut Vec<(String, Rect)>,
    ) {
        let t = carbon::of(ui);
        let is = pages.active().id == page.id;
        let response = ui.interact(rect, tab_id(page.id), Sense::click_and_drag());
        // egui has nothing hovered while something is dragged.
        let over = ui.rect_contains_pointer(rect);
        let hot = response.hovered() || (held && over);
        let p = ui.painter();
        let (font, ink) = match (is, hot) {
            (true, _) => (carbon::semibold(carbon::BODY), t.text_primary),
            (_, true) => (carbon::sans(carbon::BODY), t.text_primary),
            _ => (carbon::sans(carbon::BODY), t.text_secondary),
        };
        let room = rect.width() - 2.0 * PAD - CLOSE + 4.0;
        let name = crate::names::Name::plain(page.name.clone());
        let shown = name.fitted(ui.ctx(), &font, room);
        let cut = shown.to_string() != page.name;
        let galley = ui.fonts_mut(|f| f.layout_job(shown.job(&font, ink)));
        let at = Pos2::new(rect.left() + PAD, rect.center().y - galley.size().y / 2.0);
        p.galley(at, galley, ink);
        // Carbon's line tabs: only the line under one says how it is.
        let line = match (is, hot, pages.holds) {
            (true, _, Holds::Plots) => t.post_analysis,
            (true, _, Holds::Tables) => t.post_kpi,
            (false, true, _) => t.border_strong_01,
            (false, false, _) => t.border_subtle_00,
        };
        let under = rect.with_min_y(rect.bottom() - 2.0).with_max_x(rect.right() - 1.0);
        p.rect_filled(under, CornerRadius::ZERO, line);
        if response.has_focus() {
            carbon::focus_ring(p, t, rect, false);
        }
        // The × of the one that is open or under the pointer: with one empty tab there is nothing
        // to close.
        let only = pages.all.len() == 1 && page.root.is_none();
        if (is || (response.contains_pointer() && !held)) && !only {
            let hint = tr!("analysis-tab-close.hint", holds = pages.holds.key());
            let id = Id::unique(("close tab", page.id));
            if chrome::close_button(ui, close, id, &hint).clicked() {
                acts.push(Action::Page(Act::Close(page.id)));
            }
        }
        if response.double_clicked() {
            self.name = Some((page.id, page.name.clone(), true));
        } else if response.clicked() && !is {
            acts.push(Action::Page(Act::Open(page.id)));
        }
        carbon::context_menu(&response).show(|ui| {
            let rename = carbon::menu_item(ui, tr!("analysis-tab-rename"));
            menu.push((tr!("analysis-tab-rename").to_owned(), rename.rect));
            if rename.clicked() {
                self.name = Some((page.id, page.name.clone(), true));
                ui.close();
            }
            let close = |ui: &mut Ui| carbon::menu_danger_item(ui, tr!("analysis-tab-close"));
            let close = ui.add_enabled_ui(!only, close).inner;
            menu.push((tr!("analysis-tab-close").to_owned(), close.rect));
            if close.clicked() {
                acts.push(Action::Page(Act::Close(page.id)));
                ui.close();
            }
        });
        if !response.dragged() && !held {
            let n = page.items().len();
            let has = match (n, pages.holds) {
                (0, _) => tr!("analysis-tab-empty").to_owned(),
                (n, Holds::Plots) => tr!("analysis-tab-plots", n = n),
                (n, Holds::Tables) => tr!("analysis-tab-tables", n = n),
            };
            let name = if cut { format!("{}\n", page.name) } else { String::new() };
            let says = tr!("analysis-tab.hint", has = has, holds = pages.holds.key());
            response.hint(format!("{name}{says}"));
        }
    }

    /// The field a name is written in: Enter or a click beside it has it, Escape leaves it.
    fn field(&mut self, ui: &mut Ui, rect: Rect, acts: &mut Vec<Action>) {
        let Some((id, name, fresh)) = &mut self.name else { return };
        let mut at = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("tab name"));
        let size = rect.size() - Vec2::new(1.0, 1.0);
        let field =
            carbon::text_field(&mut at, name, ("name of tab", *id), tr!("analysis-tab-name"), size);
        if std::mem::take(fresh) {
            field.request_focus();
            select_all(ui, field.id, name.chars().count());
        } else if field.lost_focus() || !field.has_focus() {
            if !ui.input(|i| i.key_pressed(Key::Escape)) {
                acts.push(Action::Page(Act::Rename(*id, name.clone())));
            }
            self.name = None;
        }
    }
}

/// Have all of a text field's text selected: what is typed takes its place.
pub(crate) fn select_all(ui: &Ui, id: Id, len: usize) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
    state.store(ui.ctx(), id);
}

fn tab_id(page: PageId) -> Id {
    Id::unique(("analysis tab", page))
}

/// What is done to all plots of a page, from the right: the menu of its picture, the cursors and
/// the zoom that go together, and what gives all of them the same room and shows all of them. Where
/// the first of them begins.
pub(crate) fn tools(
    ui: &mut Ui,
    app: &App,
    page: &Page,
    bar: Rect,
    out: &mut Rects,
    acts: &mut Vec<Action>,
    menu: &mut Vec<(String, Rect)>,
) -> f32 {
    /// Under this the ticks are without their names, and the menu too.
    const NAMED: f32 = 700.0;
    let empty = page.root.is_none();
    let named = bar.width() >= NAMED;
    let square = |right: f32| {
        Rect::from_min_max(Pos2::new(right - BAR_H, bar.top()), Pos2::new(right, bar.bottom()))
    };
    let mut right = bar.right();
    let wide = if named { carbon::tool_width(ui, tr!("kpi-export")) } else { BAR_H };
    out.export = square(right).with_min_x(right - wide);
    let id = Id::unique("export page");
    let name = named.then_some(tr!("kpi-export"));
    let export = carbon::tool_button(ui, out.export, id, Icon::Export, name, !empty);
    if !empty {
        carbon::menu(&export).show(|ui| {
            let items = [
                (tr!("kpi-copy-tab"), tr!("analysis-copy-tab.hint"), Action::CopyAll),
                (tr!("kpi-save-tab"), tr!("kpi-save-tab.hint"), Action::SaveAll),
                (tr!("kpi-export-tab"), tr!("analysis-export-tab.hint"), Action::ExportAll),
            ];
            for (name, hint, action) in items {
                let item = carbon::menu_item(ui, name);
                menu.push((name.to_owned(), item.rect));
                if item.hint(hint).clicked() {
                    acts.push(action);
                    ui.close();
                }
            }
        });
    }
    export.hint(tr!("analysis-export.hint"));
    right -= wide + 8.0;
    let mut tick = |ui: &mut Ui, on: &mut bool, name: &str, hint: &str| {
        let width = if named { carbon::checkbox_width(ui, name) } else { 16.0 };
        let at =
            Rect::from_min_max(Pos2::new(right - width, bar.top()), Pos2::new(right, bar.bottom()));
        right -= width + 16.0;
        let middle = egui::Layout::left_to_right(egui::Align::Center);
        let mut at = ui.new_child(UiBuilder::new().max_rect(at).layout(middle).id_salt(name));
        let tick = carbon::checkbox(&mut at, on, if named { name } else { "" });
        let (rect, changed) = (tick.rect, tick.changed());
        tick.hint(if named { hint.to_owned() } else { format!("{name}: {hint}") });
        (rect, changed)
    };
    let mut multi = app.settings.multi_cursor;
    let hint = tr!("analysis-multi.hint");
    let (rect, changed) = tick(ui, &mut multi, tr!("plots-multi-cursor"), hint);
    out.multi = rect;
    if changed {
        acts.push(Action::MultiCursor(multi));
    }
    let mut linked = page.linked;
    let hint = tr!("analysis-linked.hint");
    let (rect, changed) = tick(ui, &mut linked, tr!("analysis-linked"), hint);
    out.linked = rect;
    if changed {
        acts.push(Action::Page(Act::Link(page.id, linked)));
    }
    right += 8.0;
    out.equalize = square(right);
    let id = Id::unique("equalize page");
    let same = carbon::tool_button(ui, out.equalize, id, Icon::HorizontalView, None, !empty);
    if !empty && same.clicked() {
        acts.push(Action::Equalize);
    }
    same.hint(tr!("analysis-equalize.hint"));
    right -= BAR_H;
    out.fit = square(right);
    let id = Id::unique("fit page");
    let fit = carbon::tool_button(ui, out.fit, id, Icon::FitToScreen, None, !empty);
    if !empty && fit.clicked() {
        acts.push(Action::FitAll);
    }
    fit.hint(tr!("analysis-fit.hint"));
    out.fit.left() - MARGIN
}
