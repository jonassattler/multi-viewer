//! A page of the KPIs tab as it is drawn, and what is done to it with the mouse.
//!
//! Over each table is what is set for it: what it is drawn as, and whether its labels leave out what
//! they have in common. A click on the name of a column sorts by it. A right click on a column, a row
//! or a value has everything shown relative to that. A row is dragged into another table by its
//! label, or beside one to have a table of its own.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{CornerRadius, Id, Pos2, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2};
use plotcore::Figure;
use tsmodel::Unit;

use super::charts::{self, Chart, Over};
use super::paint::{self, Frame, Hot, Widths};
use super::picture::{self, Drawn};
use super::table::{whole, By, Key, Mark, Reference, Shown, State, Table, View};
use crate::ai::pane::{ASK_AI, ASK_AI_HINT};
use crate::analysis::carry::{self, Hand, Room};
use crate::analysis::layout::{Divider, Holds, Page, PageId, Pages, Place, Refused};
use crate::analysis::tabs::{self, Bar, Menu};
use crate::app::{Action, App, Selection};
use crate::carbon::{self, Dropdown, Hint, Icon, TipLine};
use crate::chrome;
use crate::colourmap::Swatch;
use crate::export::Subject;
use crate::files::{FileId, SeriesKey};
use crate::layout::{Dragged, Item, ItemId};
use crate::names::Name;
use crate::pane::{BAR_GAP, BAR_H, MARGIN};
use crate::plot_header::{self, menu_button, Drag, BUTTON_GAP};
use crate::post;
use crate::text;
use crate::units;

/// The bar over a table, as high as a row is.
const TOP_H: f32 = paint::ROW_H;
/// Between what is said in it, and before what is set there.
const APART: f32 = 16.0;
/// The inset of its dropdowns.
const PAD: f32 = 8.0;
/// Carbon's medium tag, the widest it can be, and in it the inset of the name and what is between
/// that and the ×, which is as large as the tag is high.
const TAG_H: f32 = 24.0;
const TAG: f32 = 208.0;
const TAG_PAD: f32 = 8.0;
const TAG_GAP: f32 = 2.0;

/// What is in the menus, for the tests too.
pub const RELATIVE: &str = "Relative to This";
pub const ABSOLUTE: &str = "Clear Relative";
pub const HIDE: &str = "Hide Repeating";
/// Before what everything is relative to.
pub const RELATIVE_TO: &str = "Values relative to";
pub const AS_TEXT: &str = "Copy as Text";
pub const AS_CSV: &str = "Save as CSV";

/// Where a table was drawn last frame.
#[derive(Clone, Debug)]
pub struct TableRects {
    pub id: ItemId,
    pub rect: Rect,
    /// The bar over it, by which it is dragged: its title, and its controls.
    pub header: Rect,
    /// What it is drawn as, what is together in a chart, and whether what repeats is hidden.
    pub shown: Rect,
    pub by: Rect,
    pub hide: Rect,
    pub export: Rect,
    pub close: Rect,
    /// What all is relative to, and the × that ends that.
    pub relative: Option<(String, Rect)>,
    pub body: Rect,
    pub corner: Rect,
    /// The names of the columns in sight, the rows and the values, each with what stands there. In
    /// a chart they are where that has them, and a value is where it can be pointed at.
    pub heads: Vec<(String, Rect)>,
    pub labels: Vec<(FileId, String, Rect)>,
    pub cells: Vec<(FileId, String, String, Rect)>,
}

/// Where everything was drawn last frame.
#[derive(Clone, Debug)]
pub struct Geometry {
    pub area: Rect,
    pub bar: tabs::Rects,
    pub tables: Vec<TableRects>,
    pub dividers: Vec<Divider>,
    /// The items of the menus that are open.
    pub menu: Menu,
    /// The fields of the settings of a row while those are open.
    pub fields: Vec<(String, Rect)>,
    /// The tooltip of a chart, and what each of its lines says.
    pub tip: Option<(Rect, Vec<(String, String)>)>,
}

impl Default for Geometry {
    fn default() -> Geometry {
        Geometry {
            area: Rect::NOTHING,
            bar: tabs::Rects::default(),
            tables: Vec::new(),
            dividers: Vec::new(),
            menu: Vec::new(),
            fields: Vec::new(),
            tip: None,
        }
    }
}

/// What a table was made of: it is made anew only when that is not the same any more.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    generation: u64,
    aliases: u64,
    members: Vec<SeriesKey>,
    view: View,
    units: units::UnitsSettings,
    percent: bool,
}

struct Kept {
    of: Of,
    table: Arc<Table>,
    widths: Widths,
}

/// What a right click was on: a row, a column, or the value that is in both.
#[derive(Clone, Debug, PartialEq)]
struct Clicked {
    table: ItemId,
    reference: Reference,
}

pub struct KpiState {
    pub pages: Pages,
    pub views: HashMap<ItemId, View>,
    bar: Bar,
    /// What is dragged, if something is.
    pub hand: Hand,
    pub last: Geometry,
    kept: HashMap<ItemId, Kept>,
    /// What says where the axes of the charts are numbered.
    ruler: Option<Figure>,
    /// The value a menu is open for.
    clicked: Option<Clicked>,
    /// The row whose settings are open.
    settings: Option<FileId>,
}

impl Default for KpiState {
    fn default() -> KpiState {
        KpiState {
            pages: Pages::new(Holds::Tables),
            views: HashMap::new(),
            bar: Bar::default(),
            hand: Hand::default(),
            last: Geometry::default(),
            kept: HashMap::new(),
            ruler: None,
            clicked: None,
            settings: None,
        }
    }
}

impl KpiState {
    /// How large a page is, once one was drawn.
    pub(crate) fn room(&self) -> Option<Vec2> {
        Some(self.last.area.size()).filter(|size| size.min_elem() > 1.0)
    }

    pub fn view(&self, id: ItemId) -> View {
        self.views.get(&id).cloned().unwrap_or_default()
    }

    /// Put what is dragged somewhere. What becomes a table of its own is shown as that was which it
    /// is out of.
    pub(super) fn put(
        &mut self,
        what: Dragged,
        page: PageId,
        place: Place,
        room: Vec2,
    ) -> Result<(), Refused> {
        let from = match what {
            Dragged::Series(key) => self.pages.all.iter().find_map(|page| page.item_of(key)),
            Dragged::Member(id, _) | Dragged::Item(id) => Some(id),
        };
        // It is in one table alone, on whichever page.
        let what = match (what, from) {
            (Dragged::Series(key), Some(id)) => Dragged::Member(id, key),
            _ => what,
        };
        let id = self.pages.drop(what, page, place, room)?;
        if let Some(view) = from.and_then(|from| self.views.get(&from)).cloned() {
            self.views.entry(id).or_insert(view);
        }
        Ok(())
    }

    /// The table of an item, made if it is not what it was.
    fn table(&mut self, ctx: &egui::Context, app: &App, item: &Item) -> (Arc<Table>, Widths) {
        let of = Of {
            generation: app.generation,
            aliases: app.aliases.changes(),
            members: item.members.clone(),
            view: self.view(item.id),
            units: app.settings.units.clone(),
            percent: app.settings.relative_percent,
        };
        let kept = self.kept.remove(&item.id).filter(|kept| kept.of == of);
        let mut kept = kept.unwrap_or_else(|| {
            let table = Arc::new(app.kpi_table(item, &of.view));
            Kept { widths: Widths::of(ctx, &table), table, of }
        });
        // These change without anything being made again.
        let table = Arc::make_mut(&mut kept.table);
        for row in &mut table.rows {
            if let Some(d) = app.result(row.id) {
                (row.state, row.colours) = (app.state_of(d), app.row_colours(d));
            }
        }
        let out = (kept.table.clone(), kept.widths.clone());
        self.kept.insert(item.id, kept);
        out
    }

    // --- pictures and text ---------------------------------------------------------------------

    /// What there is to draw of some tables of the page that is open, as they are shown now.
    pub(crate) fn subject(&self, app: &App, items: &[ItemId]) -> Subject {
        let page = self.pages.active();
        let there = page.items().into_iter().filter(|item| items.contains(&item.id));
        let tables = there.filter_map(|item| {
            let kept = self.kept.get(&item.id)?;
            let seen = self.last.tables.iter().find(|it| it.id == item.id);
            Some(Drawn {
                item: item.id,
                name: name_of(app, item),
                table: kept.table.clone(),
                view: kept.of.view.clone(),
                widths: kept.widths.clone(),
                colours: (0..kept.table.columns.len()).map(|c| app.column_colours(c)).collect(),
                seen: seen.map_or(Vec2::new(600.0, 400.0), |it| it.body.size()),
            })
        });
        Subject {
            tables: tables.collect(),
            plots: Vec::new(),
            map: None,
            page: Some(page.clone()),
            x: None,
            whole: None,
            clock: false,
            drawing: app.settings.line_mode,
            units: false,
            pins: Vec::new(),
            loading: false,
        }
    }

    /// Put the values of some tables on the clipboard, one below the other.
    fn copy_text(&self, ui: &Ui, items: &[ItemId], acts: &mut Vec<Action>) {
        let kept: Vec<&Kept> = items.iter().filter_map(|id| self.kept.get(id)).collect();
        let texts: Vec<String> = kept.iter().map(|kept| picture::tabbed(&kept.table)).collect();
        ui.ctx().copy_text(texts.join("\n"));
        let rows: usize = kept.iter().map(|kept| kept.table.rows.len()).sum();
        let what = match kept.len() {
            1 => "Table".to_owned(),
            n => format!("{n} tables"),
        };
        let s = if rows == 1 { "" } else { "s" };
        acts.push(Action::Copied(format!("{what} copied as text, {rows} row{s}")));
    }

    // --- drawing -------------------------------------------------------------------------------

    fn frame(&mut self, ui: &mut Ui, app: &App, acts: &mut Vec<Action>) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        self.last.menu.clear();
        self.last.tip = None;
        self.last.fields.clear();
        // Over a table its values are copied, over a chart that is.
        let rects: Vec<(ItemId, Rect)> = self.last.tables.iter().map(|t| (t.id, t.rect)).collect();
        if let Some(id) = plot_header::copied_over(ui, &rects) {
            match self.view(id).shown {
                Shown::Table => self.copy_text(ui, &[id], acts),
                Shown::Bars | Shown::Donuts => acts.push(Action::CopyPlot(id)),
            }
        }
        let bar = Rect::from_min_size(full.min, Vec2::new(full.width(), BAR_H));
        let bar = bar.expand2(Vec2::new(MARGIN, 0.0));
        let held = self.hand.drag.is_some();
        let (pages, menu) = (&self.pages, &mut self.last.menu);
        self.last.bar = self.bar.show(ui, app, pages, bar, held, acts, menu, tools);
        if self.last.bar.as_text {
            let page = self.pages.active();
            let items: Vec<ItemId> = page.items().into_iter().map(|item| item.id).collect();
            self.copy_text(ui, &items, acts);
        }
        let area = full.with_min_y(bar.bottom() + BAR_GAP);
        self.last.area = area;

        // What is on no page any more is gone.
        let pages = &self.pages;
        self.views.retain(|id, _| pages.item(*id).is_some());
        self.kept.retain(|id, _| pages.item(*id).is_some());
        let page = self.pages.active().clone();
        let (rects, dividers) = page.lay(area);
        let mut tables = Vec::with_capacity(rects.len());
        for (id, rect) in rects {
            if let Some(item) = page.item(id) {
                tables.push(self.item(ui, app, item, rect, acts));
            }
        }
        carry::dividers(ui, &mut self.pages, &dividers, area);
        if tables.is_empty() {
            let hint = match app.files.is_empty() {
                true => "Open files with Open… or drop them onto the window",
                false => "Hover over a time series, a group or a file on the left and add KPIs",
            };
            carbon::say_in(ui, area, hint);
        }
        self.last = Geometry { tables, dividers, ..std::mem::take(&mut self.last) };
        let (last, pages) = (&self.last, &self.pages);
        let items: Vec<(ItemId, Rect)> = last.tables.iter().map(|it| (it.id, it.rect)).collect();
        let room = Room { pages, area, tabs: &last.bar.tabs, items: &items };
        self.hand.carry(ui, &room, |what, onto| app.kept_apart(pages, what, onto), acts);
    }

    fn item(
        &mut self,
        ui: &mut Ui,
        app: &App,
        item: &Item,
        rect: Rect,
        acts: &mut Vec<Action>,
    ) -> TableRects {
        let (table, widths) = self.table(ui.ctx(), app, item);
        let view = self.view(item.id);
        let mut out = TableRects {
            id: item.id,
            rect,
            header: rect.with_max_y(rect.top() + TOP_H),
            shown: Rect::NOTHING,
            by: Rect::NOTHING,
            hide: Rect::NOTHING,
            export: Rect::NOTHING,
            close: Rect::NOTHING,
            relative: None,
            body: Rect::NOTHING,
            corner: Rect::NOTHING,
            heads: Vec::new(),
            labels: Vec::new(),
            cells: Vec::new(),
        };
        let mut next = view.clone();
        let relative_to = table.relative_to.as_ref();
        let top = self.header(ui, app, item, relative_to, &mut next, &mut out, acts);
        out.body = rect.with_min_y(top);
        match view.shown {
            Shown::Table => {
                self.body(ui, app, item, (&table, &widths), &mut next, &mut out, acts);
            }
            Shown::Bars | Shown::Donuts => {
                self.chart(ui, app, item, &table, &mut next, &mut out, acts);
            }
        }
        if next != view {
            acts.push(Action::SetView(item.id, next));
        }
        out
    }

    /// What is over a table, in one line: its title and what its values are relative to, and at the
    /// right what is set for it, its export and its ×. Where the table begins, under that.
    #[allow(clippy::too_many_arguments)]
    fn header(
        &mut self,
        ui: &mut Ui,
        app: &App,
        item: &Item,
        relative_to: Option<&Name>,
        view: &mut View,
        out: &mut TableRects,
        acts: &mut Vec<Action>,
    ) -> f32 {
        let bar = out.header;
        let t = carbon::of(ui);
        let shown = Shown::ALL.map(Shown::label);
        let by = By::ALL.map(By::label);
        let list_width = |all: &[&str]| {
            let widths = all.iter().map(|s| Dropdown::inline_width(ui, s, PAD, carbon::BODY));
            widths.fold(0.0, f32::max)
        };
        let in_chart = view.shown != Shown::Table;
        let lists = [list_width(&shown), if in_chart { list_width(&by) } else { 0.0 }];
        let called = name_of(app, item);
        let title = carbon::semibold(carbon::BODY);
        let wide = |name: &Name, font: &egui::FontId| {
            let job = name.job(font, t.text_primary);
            ui.fonts_mut(|f| f.layout_job(job).size().x).ceil()
        };
        let named = carbon::checkbox_width(ui, HIDE);
        let fits = InBar {
            title: wide(&called, &title),
            hide: named,
            lists: lists[0] + lists[1],
            tag: relative_to.map(|to| {
                let words = Name::plain(RELATIVE_TO.to_owned());
                [wide(&words, &carbon::sans(carbon::BODY)), wide(to, &carbon::sans(carbon::LABEL))]
            }),
        }
        .fit(bar.width());

        // The lines under it that there is no room for in it.
        let line = |n: usize| bar.translate(Vec2::new(0.0, n as f32 * TOP_H));
        let all = bar.union(line(usize::from(fits.lists_below) + usize::from(fits.below)));
        ui.painter().rect_filled(all, CornerRadius::ZERO, t.layer_01);
        if !item.members.is_empty() && item.members.iter().all(|key| app.is_by_ai(key.file)) {
            carbon::ai_row(ui.painter(), t, bar, t.ai_aura_start_sm);
        }
        if plot_header::grip(ui, bar, Id::unique(("table header", item.id))).drag_started() {
            let (what, label) = (Dragged::Item(item.id), called.clone());
            self.hand.take(Drag { what, label, colour: None });
        }

        // The title is above the text of the first column, and what it is dragged by before it.
        let cy = bar.center().y;
        let grip = Rect::from_center_size(Pos2::new(bar.left() + 8.0, cy), Vec2::splat(16.0));
        carbon::paint_icon(ui.painter(), grip, Icon::Draggable, t.icon_secondary);
        let mut left = bar.left() + paint::PAD;
        if fits.title > 0.0 {
            let shown = called.fitted(ui.ctx(), &title, fits.title);
            let galley = ui.fonts_mut(|f| f.layout_job(shown.job(&title, t.text_primary)));
            carbon::paint_centred(ui.painter(), left, cy, galley, carbon::BODY, t.text_primary);
            if shown.text() != called.text() {
                let at = bar.with_min_x(left).with_max_x(left + fits.title);
                let id = Id::unique(("table title", item.id));
                ui.interact(at, id, Sense::hover()).hint(called.clone());
            }
            left += fits.title + APART;
        }
        if let Some(to) = relative_to {
            let line = match fits.below {
                true => line(1 + usize::from(fits.lists_below)).with_min_x(bar.left() + paint::PAD),
                false => bar.with_min_x(left),
            };
            let (close, over) = relative_tag(ui, item.id, line.left_center(), fits.tag, to);
            if over {
                view.relative = None;
            }
            out.relative = Some((to.to_string(), close));
        }
        out.close = bar.with_min_x(bar.right() - TOP_H);
        out.export = out.close.translate(Vec2::new(-TOP_H, 0.0));
        // From the first of what stands there on.
        let right = out.export.left() - BUTTON_GAP;
        let wide = if fits.named { named } else { BOX };
        let at = bar.with_max_x(right).with_min_x(right - wide);
        let wide = if fits.lists_below { 0.0 } else { APART + lists[0] + lists[1] };
        let taken = bar.with_min_x(at.left() - wide);
        plot_header::not_dragged(ui, taken, Id::unique(("set for table", item.id)));
        let id = Id::unique(("remove table", item.id));
        if chrome::close_button(ui, out.close, id, "Remove the table and its KPIs").clicked() {
            acts.push(Action::RemoveItem(item.id));
        }

        self.export(ui, item, view.shown, out.export, acts);
        let menu = &mut self.last.menu;
        let is_named = fits.named;
        let mut right = match fits.lists_below {
            // What they say is under the title.
            true => bar.left() + paint::PAD - PAD + lists[0] + lists[1],
            false => at.left() - APART,
        };
        let lists_at = line(usize::from(fits.lists_below));
        let middle = egui::Layout::left_to_right(egui::Align::Center);
        let mut cui =
            ui.new_child(UiBuilder::new().max_rect(at).layout(middle).id_salt(("hide", item.id)));
        let hide = carbon::checkbox(&mut cui, &mut view.hide, if is_named { HIDE } else { "" });
        out.hide = hide.rect;
        let hint = "Leave out of the labels what all rows have in common: it is said over them \
                    instead";
        hide.hint(if is_named { hint.to_owned() } else { format!("{HIDE}: {hint}") });

        // What is picked from a list, at the left of what was drawn before it.
        let mut pick = |ui: &mut Ui, id: &str, now: &str, all: &[&str], wide: f32, hint: &str| {
            let at = lists_at.with_max_x(right).with_min_x(right - wide);
            right = at.left();
            let id = (id.to_owned(), item.id);
            let mut cui = ui.new_child(UiBuilder::new().max_rect(at).id_salt(&id));
            let list = Dropdown::new(id, now).inline().width(wide).height(TOP_H);
            let mut picked = None;
            let list = list.pad(PAD).font(carbon::BODY).show(&mut cui, |ui| {
                for (i, name) in all.iter().enumerate() {
                    let mut is = usize::from(*name == now);
                    let option = carbon::option(ui, &mut is, 1, *name);
                    menu.push(((*name).to_owned(), option.rect));
                    if option.clicked() {
                        picked = Some(i);
                    }
                }
            });
            let rect = list.rect;
            list.hint(hint);
            (rect, picked)
        };
        if in_chart {
            let hint = format!("What is together. {}", view.by.hint());
            let (rect, picked) = pick(ui, "chart by", view.by.label(), &by, lists[1], &hint);
            out.by = rect;
            view.by = picked.map_or(view.by, |i| By::ALL[i]);
        }
        let hint = "What the KPIs are drawn as";
        let now = view.shown.label();
        let (rect, picked) = pick(ui, "table shown as", now, &shown, lists[0], hint);
        out.shown = rect;
        view.shown = picked.map_or(view.shown, |i| Shown::ALL[i]);
        all.bottom()
    }

    /// What makes a text or a picture of a table.
    fn export(&mut self, ui: &Ui, item: &Item, shown: Shown, rect: Rect, acts: &mut Vec<Action>) {
        let hint = "Export the table: copy it, or save it as text or as a picture";
        let id = Id::unique(("table export", item.id));
        let response = menu_button(ui, rect, id, Icon::Export, hint);
        let keys = plot_header::copy_keys(ui);
        let over = |of: Shown, what: &str| match (of == Shown::Table) == (shown == Shown::Table) {
            true => format!("{what}. {keys} does too, over it"),
            false => what.to_owned(),
        };
        let text = over(Shown::Table, "Copy its values for a spreadsheet, all digits of them");
        let picture = over(Shown::Bars, "Copy it as a picture, as it is shown");
        let mut as_text = false;
        carbon::menu(&response).show(|ui| {
            let mut entry = |ui: &mut Ui, name: &str, hint: &str| {
                let item = carbon::menu_item(ui, name);
                self.last.menu.push((name.to_owned(), item.rect));
                let clicked = item.hint(hint).clicked();
                if clicked {
                    ui.close();
                }
                clicked
            };
            as_text = entry(ui, AS_TEXT, &text);
            if entry(ui, AS_CSV, "Write its values into a file, with whole paths and units") {
                acts.push(Action::SaveCsv(item.id));
            }
            carbon::menu_divider(ui);
            if entry(ui, "Copy Picture", &picture) {
                acts.push(Action::CopyPlot(item.id));
            }
            if entry(ui, "Save Picture", "Save it as it is shown: PNG, JPG, SVG or PDF") {
                acts.push(Action::SavePlot(item.id));
            }
            if entry(ui, "Export Picture…", "Set its size, title and theme first") {
                acts.push(Action::Export(item.id));
            }
        });
        if as_text {
            self.copy_text(ui, &[item.id], acts);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn body(
        &mut self,
        ui: &mut Ui,
        app: &App,
        item: &Item,
        (table, widths): (&Table, &Widths),
        view: &mut View,
        out: &mut TableRects,
        acts: &mut Vec<Action>,
    ) {
        let body = out.body;
        let high = paint::height(table.rows.len());
        // Beside the bar it is scrolled with, if there is one; and only along what there is more
        // of, as a bar takes room, which would else ask for the other.
        let beside = if high > body.height() { charts::SCROLL } else { 0.0 };
        let widths = widths.in_room(body.width() - beside);
        // As much of it is there as is needed: below it the page is free.
        let content = Vec2::new(widths.all(), high);
        let under = if content.x > body.width() - beside { charts::SCROLL } else { 0.0 };
        let along = [under > 0.0, high > body.height() - under];
        // That bar is right under the last row.
        let body = body.with_max_y(body.bottom().min(body.top() + high + under));
        let mut child = ui.new_child(UiBuilder::new().max_rect(body).id_salt(("table", item.id)));
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        // Its columns are not to fade out at the edge.
        child.spacing_mut().scroll.fade.strength = 0.0;
        let area = egui::ScrollArea::new(along).auto_shrink(false);
        area.id_salt(("table rows", item.id)).show_viewport(&mut child, |ui, sight| {
            ui.allocate_exact_size(content, Sense::hover());
            let at = body.with_max_y(body.bottom().min(body.top() + content.y));
            let frame = Frame { at, scroll: sight.min.to_vec2(), widths };
            self.rows(ui, app, item, (table, &frame), view, out, acts);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn rows(
        &mut self,
        ui: &mut Ui,
        app: &App,
        item: &Item,
        (table, frame): (&Table, &Frame),
        view: &mut View,
        out: &mut TableRects,
        acts: &mut Vec<Action>,
    ) {
        let rows = frame.rows(table.rows.len());
        // The values first: what is over them takes the pointer from them.
        let values = frame.values();
        let on_values = ui.interact(values, Id::unique(("values of table", item.id)), Sense::CLICK);
        let over = on_values.hover_pos().and_then(|p| frame.value_at(p, table.rows.len()));
        let mut hot = Hot { row: over.map(|(r, _)| r), ..Hot::default() };
        hot.selected = rows.clone().find(|&r| app.selection == selection(table.rows[r].id));

        let mut widgets: Vec<(usize, Response)> = Vec::new();
        for r in rows.clone() {
            let below = frame.at.with_min_y(values.top());
            let rect = frame.label(r).intersect(below);
            if rect.is_negative() {
                continue;
            }
            let id = Id::unique(("row of table", item.id, table.rows[r].id));
            let response = ui.interact(rect, id, Sense::click_and_drag());
            if response.hovered() {
                hot.row = Some(r);
            }
            widgets.push((r, response));
        }
        let mut heads: Vec<(usize, Response)> = Vec::new();
        for c in frame.columns() {
            let rect = frame.head(c).intersect(frame.at.with_min_x(values.left()));
            let id = Id::unique(("column of table", item.id, &table.columns[c].name));
            let response = ui.interact(rect, id, Sense::click());
            if response.hovered() {
                hot.head = Some(c);
            }
            heads.push((c, response));
        }
        let corner =
            ui.interact(frame.corner(), Id::unique(("corner of table", item.id)), Sense::click());
        hot.corner = corner.hovered();

        let t = carbon::of(ui);
        paint::paint(ui.painter(), t, table, view.sorted.as_ref(), frame, hot);
        // What the keys are on: a whole row, or a name.
        let rows_on = widgets.iter().filter(|(_, response)| response.has_focus());
        let rows_on =
            rows_on.map(|(_, r)| Rect::from_x_y_ranges(frame.at.x_range(), r.rect.y_range()));
        let heads_on = heads.iter().map(|(_, response)| response).chain([&corner]);
        let heads_on = heads_on.filter(|response| response.has_focus()).map(|r| r.rect);
        for rect in rows_on.chain(heads_on) {
            carbon::focus_ring(ui.painter(), t, rect, false);
        }

        // --- what is done to it ---
        for (r, response) in widgets {
            if table.rows[r].state == State::Waits {
                // Its values stay until there are others.
                let at = paint::dot_of(response.rect).expand(4.0);
                let salt = ("waits", table.rows[r].id);
                let mut over = ui.new_child(UiBuilder::new().max_rect(at).id_salt(salt));
                over.set_clip_rect(response.rect.intersect(ui.clip_rect()));
                over.painter().rect_filled(at, CornerRadius::ZERO, t.layer_01);
                carbon::spinner(ui, 16.0).paint_at(&over, at);
            }
            out.labels.push((
                table.rows[r].id,
                super::table::written(&table.rows[r].label).to_string(),
                response.rect,
            ));
            if table.rows[r].ai {
                let mut over = ui.new_child(UiBuilder::new().max_rect(response.rect));
                over.set_clip_rect(response.rect.intersect(ui.clip_rect()));
                let at = paint::ai_label_of(response.rect);
                let key = key_of(table.rows[r].id);
                crate::ai::label::label_of(&over, app, key, at, acts);
            }
            self.row(app, item, (table, r), view, response, acts);
        }
        for (c, response) in heads {
            let column = &table.columns[c];
            out.heads.push((column.label(), response.rect));
            if response.clicked() {
                view.sort(Key::Column(column.name.clone()));
            }
            let to = Reference::Column(column.name.clone());
            let menu = &mut self.last.menu;
            carbon::context_menu(&response).show(|ui| relative_item(ui, view, to, menu));
            let units = match column.unit {
                Some(_) => "",
                None => "\nIts values are in different units, each beside its own",
            };
            response.hint(format!(
                "{}{units}\nClick to sort by it, right click to have every row relative to it",
                column.label()
            ));
        }
        out.corner = corner.rect;
        if corner.clicked() {
            view.sort(Key::Label);
        }
        let all = super::table::written(&table.corner);
        let hint = match table.corner.is_empty() {
            true => Name::plain("Where the KPIs are from\nClick to sort by it"),
            false => Name::plain("What all rows have in common: ")
                .and(&all)
                .with("\nClick to sort the rows by the rest"),
        };
        corner.hint(hint);

        if on_values.secondary_clicked() {
            let of = over.map(|(r, c)| Mark { row: Some(r), column: Some(c) });
            let reference = of.and_then(|mark| reference(table, mark));
            self.clicked = reference.map(|reference| Clicked { table: item.id, reference });
        }
        if on_values.clicked() {
            if let Some((r, _)) = over {
                acts.push(Action::Select(selection(table.rows[r].id)));
            }
        }
        if let Some(clicked) = self.clicked.clone().filter(|c| c.table == item.id) {
            let menu = &mut self.last.menu;
            carbon::context_menu(&on_values)
                .show(|ui| relative_item(ui, view, clicked.reference, menu));
        }
        for r in rows {
            let row = &table.rows[r];
            for c in frame.columns() {
                let rect = frame.cell(r, c).intersect(values);
                if !rect.is_negative() {
                    let text = table.said(r, c).unwrap_or_default();
                    out.cells.push((row.id, table.columns[c].name.clone(), text, rect));
                }
            }
        }
        if let Some((r, c)) = over {
            let row = &table.rows[r];
            let hint = match &row.state {
                State::Failed(why) => Name::plain(why.clone()),
                _ => told(table, r, c),
            };
            // Under the value, and not under all of them.
            carbon::only_at(&on_values, frame.cell(r, c).intersect(values)).hint(hint);
        }
    }

    /// The KPIs as bars or as donuts, over a legend that stays while they are scrolled.
    #[allow(clippy::too_many_arguments)]
    fn chart(
        &mut self,
        ui: &mut Ui,
        app: &App,
        item: &Item,
        table: &Table,
        view: &mut View,
        out: &mut TableRects,
        acts: &mut Vec<Action>,
    ) {
        let body = out.body.shrink2(Vec2::new(paint::PAD, 8.0));
        let chart = Chart::of(table, view, |i| app.column_colours(i));
        if chart.panels.is_empty() {
            let waits = table.rows.iter().any(|row| row.state == State::Waits);
            let why =
                if waits { "The KPIs are being made…" } else { "There are no values to draw" };
            carbon::say_in(ui, body, why);
            return;
        }
        let ctx = ui.ctx().clone();
        let legend = chart.legend(&ctx, body.width() - charts::SCROLL);
        // A long one leaves the chart most of the room, and is scrolled by itself.
        let high = legend.size.y.min((body.height() * 0.35).max(24.0));
        // Its colours begin where the chart does.
        let left = body.left() - charts::KEY_LEFT;
        let foot = body.with_min_y(body.bottom() - high).with_min_x(left);
        let over = body.with_max_y(foot.top() - 12.0);
        let ruler = self.ruler.get_or_insert_with(crate::figure::base_figure);
        let laid = chart.lay_scrolled(&ctx, ruler, over.size());

        let mut hot: Option<Over> = None;
        let mut parts: Vec<(Rect, &charts::Laid, Pos2, egui::Painter)> = Vec::new();
        for (name, room, laid) in [("chart", over, &laid), ("legend", foot, &legend)] {
            let mut child = ui.new_child(UiBuilder::new().max_rect(room).id_salt((name, item.id)));
            child.set_clip_rect(room.intersect(ui.clip_rect()));
            // Only along what there is more of: a bar that is there would else keep itself.
            let along = [laid.size.x > room.width(), laid.size.y > room.height()];
            let area = egui::ScrollArea::new(along).auto_shrink(false).id_salt((name, item.id));
            let (at, painter) = area
                .show(&mut child, |ui| {
                    let (rect, _) = ui.allocate_exact_size(laid.size, Sense::hover());
                    (rect.min, ui.painter().clone())
                })
                .inner;
            parts.push((room, laid, at, painter));
        }
        // All that is drawn first: what its rows are done with is over it.
        let mut on: Vec<(Response, Option<Over>)> = Vec::new();
        for (i, (room, laid, at, _)) in parts.iter().enumerate() {
            let response =
                ui.interact(*room, Id::unique(("chart of table", item.id, i)), Sense::CLICK);
            let under = |p: Pos2| laid.over(p - at.to_vec2());
            let over = response.hover_pos().and_then(under);
            hot = hot.or(over);
            on.push((response, over));
        }
        let mut rows: Vec<(usize, Response)> = Vec::new();
        for (room, laid, at, _) in &parts {
            for (i, text) in laid.texts.iter().enumerate() {
                // In the legend with the colour before it.
                let rect = laid.keys.get(i).map_or(text.rect.expand(2.0), |(_, _, whole)| *whole);
                let rect = rect.translate(at.to_vec2()).intersect(*room);
                let Some(mark) = text.of.filter(|_| rect.is_positive()) else { continue };
                match mark {
                    Mark { row: Some(r), .. } => {
                        let id = table.rows[r].id;
                        out.labels.push((id, text.whole.to_string(), rect));
                        // Where it is there more than once, the first is what it is dragged by.
                        if rows.iter().all(|(row, _)| *row != r) {
                            let id = Id::unique(("row of table", item.id, id));
                            let response = ui.interact(rect, id, Sense::click_and_drag());
                            if response.hovered() {
                                hot = Some(Over::Of(mark));
                            }
                            rows.push((r, response));
                        }
                    }
                    Mark { column: Some(c), .. } => {
                        out.heads.push((table.columns[c].label(), rect));
                    }
                    Mark { .. } => {}
                }
            }
            for (place, bit) in &laid.bits {
                let p = place.middle() + at.to_vec2();
                if room.contains(p) {
                    let name = table.columns[bit.column].name.clone();
                    let rect = Rect::from_center_size(p, Vec2::splat(2.0));
                    let text = super::table::value(bit.value);
                    out.cells.push((table.rows[bit.row].id, name, text, rect));
                }
            }
        }
        let t = carbon::of(ui);
        for (_, laid, at, painter) in &parts {
            charts::paint(painter, t, &chart, laid, *at, hot);
        }
        for (r, response) in rows {
            if response.has_focus() {
                carbon::focus_ring(ui.painter(), t, response.rect, false);
            }
            self.row(app, item, (table, r), view, response, acts);
        }

        for ((response, over), (_, laid, at, _)) in on.into_iter().zip(&parts) {
            let of = over.map(|over| match over {
                Over::Bit(bit) => Mark { row: Some(bit.row), column: Some(bit.column) },
                Over::Of(mark) => mark,
            });
            if response.secondary_clicked() {
                let reference = of.and_then(|mark| reference(table, mark));
                self.clicked = reference.map(|reference| Clicked { table: item.id, reference });
            }
            if let Some(clicked) = self.clicked.clone().filter(|c| c.table == item.id) {
                let menu = &mut self.last.menu;
                carbon::context_menu(&response)
                    .show(|ui| relative_item(ui, view, clicked.reference, menu));
            }
            if let Some(r) = of.and_then(|mark| mark.row).filter(|_| response.clicked()) {
                acts.push(Action::Select(selection(table.rows[r].id)));
            }
            match of {
                // Not over a menu that was opened here.
                Some(Mark { row: Some(r), column: Some(c) })
                    if !egui::Popup::is_any_open(&ctx) && self.hand.drag.is_none() =>
                {
                    let lines = tip(&chart, table, view.by, (r, c), app.dark);
                    let id = Id::unique(("value of chart", item.id));
                    let rect = carbon::chart_tooltip(ui, id, &lines);
                    let says = |line: &TipLine| (line.label.clone(), line.value.to_string());
                    self.last.tip = rect.map(|rect| (rect, lines.iter().map(says).collect()));
                }
                Some(mark @ Mark { row: None, column: Some(c) }) => {
                    let name = table.columns[c].label();
                    let p = response.hover_pos().unwrap_or_default() - at.to_vec2();
                    let near = |text: &&charts::Text| {
                        let more = text.rect.expand(8.0).contains(p) || !laid.keys.is_empty();
                        text.of == Some(mark) && more
                    };
                    let text = laid.texts.iter().find(near);
                    let rect = text.map_or(response.rect, |text| text.rect.translate(at.to_vec2()));
                    carbon::only_at(&response, rect)
                        .hint(format!("{name}\nRight click to have every row relative to it"));
                }
                _ => {}
            }
        }
    }

    /// What is done to a row by its label.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        app: &App,
        item: &Item,
        (table, r): (&Table, usize),
        view: &mut View,
        response: Response,
        acts: &mut Vec<Action>,
    ) {
        let row = &table.rows[r];
        let key = key_of(row.id);
        if response.clicked() {
            acts.push(Action::Select(selection(row.id)));
        }
        if response.drag_started() {
            let what = match item.is_group() {
                true => Dragged::Member(item.id, key),
                false => Dragged::Item(item.id),
            };
            let colour = Some(Swatch::One(row.colours[usize::from(app.dark)]));
            self.hand.take(Drag { what, label: whole(&row.path), colour });
        }
        let menu = &mut self.last.menu;
        let mut open_settings = false;
        carbon::context_menu(&response).show(|ui| {
            relative_item(ui, view, Reference::Row(row.id), menu);
            carbon::menu_divider(ui);
            let settings = carbon::menu_item(ui, "Settings");
            menu.push(("Settings".to_owned(), settings.rect));
            if settings.hint("The settings of the script that made it").clicked() {
                open_settings = true;
                ui.close();
            }
            let ask = carbon::menu_item(ui, ASK_AI);
            menu.push((ASK_AI.to_owned(), ask.rect));
            if ask.hint(ASK_AI_HINT).clicked() {
                acts.push(Action::AskAi(vec![key.into()]));
                ui.close();
            }
            carbon::menu_divider(ui);
            let remove = carbon::menu_danger_item(ui, "Remove");
            menu.push(("Remove".to_owned(), remove.rect));
            if remove.clicked() {
                acts.push(Action::RemoveResult(row.id));
                ui.close();
            }
        });
        if open_settings {
            self.settings = Some(row.id);
        } else if self.settings == Some(row.id) {
            let mut open = true;
            let fields = &mut self.last.fields;
            carbon::field_menu(&response, &mut open, |ui| {
                *fields = post::ui::settings_fields(ui, app, row.id, acts).fields;
            });
            if !open {
                self.settings = None;
            }
        }
        if !response.dragged() {
            let hint = whole(&row.path).with(
                "\nClick to see how it was made, right click for its settings. Drag it to another \
                 table, or beside one to have a table of its own",
            );
            let hint = match &row.state {
                State::Failed(why) => Name::plain(format!("{why}\n")).and(&hint),
                _ => hint,
            };
            response.hint(hint);
        }
    }
}

/// What is said of a value of a chart, as Carbon Charts does: where it is, what it is, and last what
/// has its colour.
fn tip(chart: &Chart, table: &Table, by: By, (r, c): (usize, usize), dark: bool) -> Vec<TipLine> {
    let (row, column) = (&table.rows[r], &table.columns[c]);
    let line = |label: &str, value: Name| TipLine { label: label.to_owned(), value, colour: None };
    let value = row.cells[c].unwrap_or_default();
    let said = format!("{}{}", text::number(value), value_unit(&row.units[c]));
    let of_row = line("Row", whole(&row.path));
    let of_kpi = line("KPI", Name::plain(column.name.clone()));
    let (first, mut last) = if by == By::Row { (of_row, of_kpi) } else { (of_kpi, of_row) };
    let part = if by == By::Row { c } else { r };
    last.colour = Some(chart.parts[part].colours[usize::from(dark)]);
    let mut lines = vec![first, line("Value", Name::plain(said))];
    if chart.donuts {
        let groups = chart.panels.iter().flat_map(|p| &p.groups);
        let is = |g: &&charts::Group| g.bits.iter().any(|b| (b.row, b.column) == (r, c));
        if let Some(group) = { groups }.find(is) {
            let all: f64 = group.bits.iter().map(|b| b.value).sum();
            lines.push(line("Share", Name::plain(charts::percent(value / all))));
        }
    }
    lines.push(last);
    lines
}

/// What a value is, whole.
fn told(table: &Table, r: usize, c: usize) -> Name {
    let (row, column) = (&table.rows[r], &table.columns[c]);
    let value = row.cells[c].map_or_else(|| "empty".to_owned(), text::number);
    let unit = value_unit(&row.units[c]);
    Name::plain(format!("{} of ", column.name))
        .and(&whole(&row.path))
        .with(&format!("\n{value}{unit}"))
}

/// What everything is relative to where that is a row, a column or a value of a table as it is now.
fn reference(table: &Table, mark: Mark) -> Option<Reference> {
    let row = mark.row.map(|r| table.rows[r].id);
    let column = mark.column.map(|c| table.columns[c].name.clone());
    match (row, column) {
        (Some(row), Some(column)) => Some(Reference::Value(row, column)),
        (Some(row), None) => Some(Reference::Row(row)),
        (None, Some(column)) => Some(Reference::Column(column)),
        (None, None) => None,
    }
}

/// A unit after a value.
pub(super) fn value_unit(unit: &Unit) -> String {
    match unit.label() {
        "" => String::new(),
        unit => format!(" {}", units::shown(unit)),
    }
}

fn selection(id: FileId) -> Selection {
    Selection::Series(key_of(id))
}

/// The one series of a result.
fn key_of(id: FileId) -> SeriesKey {
    SeriesKey { file: id, series: tsmodel::SeriesId(0) }
}

/// What a table is called: by the scripts that made what is in it.
pub(super) fn name_of(app: &App, item: &Item) -> Name {
    let mut names: Vec<Name> = Vec::new();
    for d in item.members.iter().filter_map(|key| app.result(key.file)) {
        let name = app.marked_if_ai(d.key(), Name::plain(d.name.clone()));
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Name::list(&names, 3)
}

/// The item of a menu that has everything relative to something, or not any more.
fn relative_item(ui: &mut Ui, view: &mut View, to: Reference, menu: &mut Menu) {
    let is = view.relative.as_ref() == Some(&to);
    let (name, hint) = match (is, &to) {
        (true, _) => (ABSOLUTE, "Show the values as they are again"),
        (_, Reference::Value(..)) => (RELATIVE, "Divide every value of the table by this one"),
        (_, Reference::Column(_)) => {
            (RELATIVE, "Divide the values of each row by the one it has in this column")
        }
        (_, Reference::Row(_)) => {
            (RELATIVE, "Divide the values of each column by the one in this row")
        }
    };
    let item = carbon::menu_item(ui, name);
    menu.push((name.to_owned(), item.rect));
    if item.hint(hint).clicked() {
        view.relative = if is { None } else { Some(to) };
        ui.close();
    }
    if view.relative.is_some() && !is {
        let clear = carbon::menu_item(ui, ABSOLUTE);
        menu.push((ABSOLUTE.to_owned(), clear.rect));
        if clear.hint("Show the values as they are again").clicked() {
            view.relative = None;
            ui.close();
        }
    }
}

/// How wide a checkbox is that has no name.
const BOX: f32 = 16.0;

/// How wide all is that belongs into the bar over a table where there is room for it: the title, the
/// checkbox with its name, the lists, and, where the values are relative, what says so and to what.
struct InBar {
    title: f32,
    hide: f32,
    lists: f32,
    tag: Option<[f32; 2]>,
}

/// What of that there is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fits {
    title: f32,
    /// Whether the checkbox has its name beside it.
    named: bool,
    /// How wide the name in the tag is.
    tag: f32,
    /// Whether the lists, and whether the tag, have a line of their own under the bar.
    lists_below: bool,
    below: bool,
}

impl InBar {
    /// A narrow bar first goes without the name of the checkbox, then shortens the title and what
    /// all is relative to, and only then has another line: for that, and at the last for the lists.
    fn fit(&self, width: f32) -> Fits {
        /// What is left of a title and of a name in a tag at the least.
        const LEAST: f32 = 64.0;
        let free = |hide: f32| {
            let fixed = paint::PAD + APART + hide + BUTTON_GAP + 2.0 * TOP_H;
            width - fixed - APART - self.lists
        };
        let around = TAG_PAD + TAG_GAP + TAG_H;
        let (words, name) = match self.tag {
            Some([words, name]) => (APART + words + TAG_PAD + around, name.min(TAG - around)),
            None => (0.0, 0.0),
        };
        let (title, named) = (self.title, true);
        let all = Fits { title, named, tag: name, lists_below: false, below: false };
        if self.title + words + name <= free(self.hide) {
            return all;
        }
        let room = free(BOX);
        if self.title.min(LEAST) + words + name.min(LEAST) <= room {
            let title = (room - words - name).clamp(self.title.min(LEAST), self.title);
            let tag = name.min(room - words - title);
            return Fits { title, named: false, tag, ..all };
        }
        if self.tag.is_some() {
            let name = name.min(width - 2.0 * paint::PAD - (words - APART));
            let bar = InBar { tag: None, ..*self };
            return Fits { tag: name.max(0.0), below: true, ..bar.fit(width) };
        }
        // They do not fit even with no title.
        if room < -APART && self.lists > 0.0 {
            return Fits { lists_below: true, ..InBar { lists: 0.0, ..*self }.fit(width) };
        }
        // Of a title that is shorter there is nothing to read.
        let title = if room < LEAST / 2.0 { 0.0 } else { room };
        Fits { title, named: false, ..all }
    }
}

/// What everything is relative to, in Carbon's dismissible tag, after what that means, from `at` on
/// and with that much room for its name. Its ×, and whether that was clicked.
fn relative_tag(ui: &mut Ui, id: ItemId, at: Pos2, room: f32, to: &Name) -> (Rect, bool) {
    const H: f32 = TAG_H;
    let t = carbon::of(ui);
    let cy = at.y;
    let font = carbon::sans(carbon::BODY);
    let says = ui.painter().layout_no_wrap(RELATIVE_TO.to_owned(), font, t.text_secondary);
    let left = at.x + says.size().x.ceil() + TAG_PAD;
    carbon::paint_centred(ui.painter(), at.x, cy, says, carbon::BODY, t.text_secondary);

    let tag = t.tag_purple;
    let font = carbon::sans(carbon::LABEL);
    let shown = to.fitted(ui.ctx(), &font, room);
    let cut = shown.text() != to.text();
    let galley = ui.fonts_mut(|f| f.layout_job(shown.job(&font, tag.text)));
    let size = Vec2::new(galley.size().x.ceil() + TAG_PAD + TAG_GAP + H, H);
    let rect = Rect::from_min_size(Pos2::new(left, cy - H / 2.0), size);
    carbon::paint_tag(ui.painter(), rect, tag.background);
    carbon::paint_centred(ui.painter(), left + TAG_PAD, cy, galley, carbon::LABEL, tag.text);
    let close = rect.with_min_x(rect.right() - H);
    if cut {
        let name = Id::unique(("relative to", id));
        ui.interact(rect.with_max_x(close.left()), name, Sense::hover()).hint(to.clone());
    }
    let button = Id::unique(("not relative", id));
    plot_header::not_dragged(ui, close, button);
    let response = ui.interact(close, button, Sense::click());
    if response.hovered() {
        carbon::paint_tag(ui.painter(), close, tag.hover);
    }
    let icon = Rect::from_center_size(close.center(), Vec2::splat(16.0));
    carbon::paint_icon(ui.painter(), icon, Icon::Close, tag.text);
    if response.has_focus() {
        ui.painter().circle_stroke(close.center(), H / 2.0 - 1.0, Stroke::new(2.0, t.focus));
    }
    let clicked = response.clicked();
    response.hint("Show the values as they are again");
    (close, clicked)
}

/// What is at the right of the bar: what is done to all tables of the page. Where it begins.
fn tools(
    ui: &mut Ui,
    _app: &App,
    page: &Page,
    bar: Rect,
    out: &mut tabs::Rects,
    acts: &mut Vec<Action>,
    menu: &mut Menu,
) -> f32 {
    let empty = page.root.is_none();
    let named = (bar.width() >= 700.0).then_some("Export");
    let wide = named.map_or(BAR_H, |name| carbon::tool_width(ui, name));
    out.export = bar.with_min_x(bar.right() - wide);
    let id = Id::unique("export tables");
    let export = carbon::tool_button(ui, out.export, id, Icon::Export, named, !empty);
    if !empty {
        carbon::menu(&export).show(|ui| {
            let items = [
                ("Copy Tab", "Copy all tables of this tab as one picture", Action::CopyAll),
                ("Save Tab", "Save them as one picture: PNG, JPG, SVG or PDF", Action::SaveAll),
                ("Export Tab…", "Set its size, title and theme first", Action::ExportAll),
            ];
            let text = carbon::menu_item(ui, AS_TEXT);
            menu.push((AS_TEXT.to_owned(), text.rect));
            let hint = "Copy the values of all tables for a spreadsheet, one below the other";
            if text.hint(hint).clicked() {
                out.as_text = true;
                ui.close();
            }
            carbon::menu_divider(ui);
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
    export.hint("Copy or save the tables of this tab");
    let bar = bar.with_max_x(out.export.left() - 8.0);
    out.equalize = bar.with_min_x(bar.right() - BAR_H);
    let id = Id::unique("equalize tables");
    let same = carbon::tool_button(ui, out.equalize, id, Icon::HorizontalView, None, !empty);
    if !empty && same.clicked() {
        acts.push(Action::Equalize);
    }
    same.hint("Equalize: give the tables beside one another the same room");
    out.equalize.left() - MARGIN
}

pub fn show(ui: &mut Ui, app: &mut App) {
    let mut acts = Vec::new();
    let mut state = std::mem::take(&mut app.kpi);
    state.frame(ui, app, &mut acts);
    app.kpi = state;
    // The other tabs have nothing on the screen.
    app.map.pointed.clear();
    app.map.last = crate::geo::map::Geometry::default();
    app.geo.last.map = None;
    for act in acts {
        app.act(act);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_is_in_one_line_and_a_narrow_one_leaves_out_what_matters_least_first() {
        let bar = InBar { title: 120.0, hide: 130.0, lists: 200.0, tag: Some([110.0, 90.0]) };
        // From wide to narrow: what there is only gets less, and never more than there is room for.
        let mut last: Option<Fits> = None;
        let mut seen = Vec::new();
        for width in (220..=1200).rev().map(|w| w as f32) {
            let fits = bar.fit(width);
            let hide = if fits.named { bar.hide } else { BOX };
            let right = hide + BUTTON_GAP + 2.0 * TOP_H;
            let tag = TAG_PAD + 110.0 + TAG_PAD + TAG_GAP + TAG_H + fits.tag;
            let lists = if fits.lists_below { 0.0 } else { bar.lists };
            let mut used = paint::PAD + lists + APART + right;
            used += if fits.title > 0.0 { fits.title + APART } else { 0.0 };
            used += if fits.below { 0.0 } else { APART + tag };
            assert!(used <= width + 0.1, "{used} of {width}: {fits:?}");
            assert!(!fits.below || paint::PAD + tag + paint::PAD <= width + 0.1, "{fits:?}");
            assert!(!fits.named || fits.title == bar.title, "{fits:?}");
            assert!(fits.title == 0.0 || fits.title >= 32.0, "nothing to read: {fits:?}");
            assert!(!fits.lists_below || fits.below, "the lists are the last to go: {fits:?}");
            if let Some(last) = last {
                let less = last.below <= fits.below && last.lists_below <= fits.lists_below;
                assert!(less, "{width}: {fits:?} after {last:?}");
            }
            let is = (fits.named, fits.title == bar.title && fits.tag == 90.0, fits.below);
            if seen.last() != Some(&is) {
                seen.push(is);
            }
            last = Some(fits);
        }
        let first = [(true, true, false), (false, true, false), (false, false, false)];
        assert_eq!(seen[..3], first, "{seen:?}");
        assert!(last.is_some_and(|fits| fits.below && fits.lists_below));
        // A table has one list only: that has room in nearly every bar.
        let table = InBar { tag: None, lists: 116.0, ..bar }.fit(240.0);
        assert!(!table.below && !table.lists_below, "{table:?}");
    }
}
