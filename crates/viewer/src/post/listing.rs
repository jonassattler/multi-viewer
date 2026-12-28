//! The field of a setting that lists series, as Carbon's contained list: what it is called, a row for
//! each entry, and below them a + that adds one at the end. A row has what it is dragged by, its number,
//! its alias, its series, and what takes it out. An entry is without a series at first. Until it has one
//! the list is not used.

use std::hash::Hash;
use std::sync::Arc;

use egui::{
    pos2, vec2, Align, CursorIcon, EventFilter, Id, Key, Layout, Order, Pos2, Rect, RichText,
    Sense, Stroke, Ui, UiBuilder, Vec2,
};
use serde_json::Value;
use tsmodel::SeriesId;

use super::chosen::{self, Entry, Listed};
use super::ui::CHANNELS_W;
use super::{MadeOf, Setting};
use crate::app::App;
use crate::carbon::{self, Hint, Icon};
use crate::names::Name;
use crate::plot_header::paint_held;
use crate::search::Pattern;
use crate::tr;
use crate::typeahead::{self, Best, Keys};

/// How high the title and each row are, which is Carbon's small size, and the fields in a row.
const ROW_H: f32 = 32.0;
const FIELD_H: f32 = 24.0;
/// How wide the parts of a row are: what it is dragged by, its number, its alias, and what is between
/// that and its series.
const GRIP_W: f32 = 24.0;
const NUMBER_W: f32 = 28.0;
const ALIAS_W: f32 = 96.0;
const COLON_W: f32 = 16.0;

/// The entries from one frame to the next. Those that are not finished are here alone, as nothing is
/// set to them.
#[derive(Clone, Default)]
struct Kept {
    /// What the setting was when they were as they are.
    of: Value,
    entries: Vec<Entry>,
    /// What tells them from one another, wherever they are moved.
    ids: Vec<u64>,
    next: u64,
    /// Whether one was added in the last frame, which moved the + down.
    added: bool,
}

impl Kept {
    /// The entries of a setting that is `now` this: those there are, unless it was set by another.
    fn at(mut self, now: &Value) -> Kept {
        if self.of != *now {
            self.of = now.clone();
            let entries = chosen::entries(now);
            if entries != self.entries {
                self.ids = (self.next..).take(entries.len()).collect();
                self.next += entries.len() as u64;
                self.entries = entries;
            }
        }
        self
    }

    fn change(&mut self, change: Change) {
        match change {
            Change::Add => {
                self.entries.push(Entry::default());
                self.ids.push(self.next);
                self.next += 1;
                self.added = true;
            }
            Change::Take(i) => {
                self.entries.remove(i);
                self.ids.remove(i);
            }
            Change::Move(from, to) => {
                let one = self.entries.remove(from);
                self.entries.insert(to, one);
                let id = self.ids.remove(from);
                self.ids.insert(to, id);
            }
        }
    }
}

/// What there is to do with the entries, one of them in a frame.
#[derive(Clone, Copy)]
enum Change {
    Add,
    Take(usize),
    /// The first to where the second is.
    Move(usize, usize),
}

/// The field, as wide as there is room: where it is, and what the setting is then, if that was changed.
/// It may have entries without a series: [`Setting::takes`] says whether it can be used. What can be
/// clicked goes into `drawn`.
pub(super) fn field(
    ui: &mut Ui,
    app: &App,
    salt: impl Hash + std::fmt::Debug,
    source: MadeOf,
    (setting, now): (&Setting, &Value),
    drawn: &mut Vec<(String, Rect)>,
) -> (Rect, Option<Value>) {
    let id = Id::unique(("post channels", salt));
    let mut kept = ui.data(|d| d.get_temp::<Kept>(id)).unwrap_or_default().at(now);
    let before = kept.entries.clone();
    let mut change = None;
    let field = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        title(ui, setting);
        let mut rows = Rows { app, id, source, setting, kept: &mut kept, drawn };
        let shown: Vec<Shown> = (0..rows.kept.entries.len()).map(|i| rows.show(ui, i)).collect();
        change = shown.iter().find_map(|row| row.change);
        change = change.or_else(|| moved(ui, id, &kept, &shown));
        if add(ui, id, std::mem::take(&mut kept.added), drawn) {
            change = Some(Change::Add);
        }
        says(ui, &kept.entries);
    });
    if let Some(change) = change {
        kept.change(change);
    }
    let new = (kept.entries != before).then(|| chosen::of_entries(&kept.entries));
    ui.data_mut(|d| d.insert_temp(id, kept));
    (field.response.rect, new)
}

/// A line below a row, which every one has.
fn divider(ui: &Ui, row: Rect) {
    let line = Stroke::new(1.0, carbon::of(ui).border_subtle_01);
    ui.painter().hline(row.x_range(), row.bottom() - 0.5, line);
}

/// What the list is called, over it.
fn title(ui: &mut Ui, setting: &Setting) {
    let t = carbon::of(ui);
    let size = vec2(ui.available_width(), ROW_H);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let font = carbon::semibold(carbon::BODY);
    let name = Name::plain(&*setting.title).fitted(ui.ctx(), &font, size.x);
    let galley = ui.fonts_mut(|f| f.layout_job(name.job(&font, t.text_primary)));
    let y = rect.center().y;
    carbon::paint_centred(ui.painter(), rect.left(), y, galley, 0.0, t.text_primary);
    if !setting.description.is_empty() {
        response.hint(&*setting.description);
    }
    divider(ui, rect);
}

/// The last row, whose + adds an entry after all others. It is kept in sight where that moved it. Whether
/// it was clicked.
fn add(ui: &mut Ui, id: Id, moved: bool, drawn: &mut Vec<(String, Rect)>) -> bool {
    let size = vec2(ui.available_width(), ROW_H);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if moved {
        ui.scroll_to_rect(rect, None);
    }
    drawn.push(("add".to_owned(), rect));
    let icon = rect.with_max_x(rect.left() + GRIP_W);
    carbon::row_button_at(ui, rect, id.with("add"), (Icon::Add, icon), tr!("post-listed-add"))
        .clicked()
}

/// A row as it was drawn.
struct Shown {
    rect: Rect,
    /// What it is dragged by.
    grip: egui::Response,
    change: Option<Change>,
}

/// What the rows are drawn of.
struct Rows<'a> {
    app: &'a App,
    id: Id,
    source: MadeOf,
    setting: &'a Setting,
    kept: &'a mut Kept,
    drawn: &'a mut Vec<(String, Rect)>,
}

impl Rows<'_> {
    fn show(&mut self, ui: &mut Ui, i: usize) -> Shown {
        let t = carbon::of(ui);
        let id = self.id.with(self.kept.ids[i]);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
        divider(ui, rect);
        let within = UiBuilder::new().max_rect(rect).id_salt(id);
        let ui = &mut ui.new_child(within.layout(Layout::left_to_right(Align::Center)));
        ui.spacing_mut().item_spacing.x = 0.0;

        let at = |x: f32, width: f32| Rect::from_min_size(pos2(x, rect.top()), vec2(width, ROW_H));
        let mut change = None;
        let grip = at(rect.left(), GRIP_W);
        self.drawn.push((format!("grip {i}"), grip));
        let grip = carbon::grip_at(ui, grip, id.with("grip"));
        if grip.dragged() {
            ui.multiply_opacity(0.5);
        }
        if grip.has_focus() {
            // The arrows are for this, and not to go to another widget.
            let filter = EventFilter { vertical_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(grip.id, filter));
            let pressed = |key| ui.input(|input| input.key_pressed(key));
            if pressed(Key::ArrowUp) && i > 0 {
                change = Some(Change::Move(i, i - 1));
            } else if pressed(Key::ArrowDown) && i + 1 < self.kept.entries.len() {
                change = Some(Change::Move(i, i + 1));
            }
        }
        let grip = grip.hint(tr!("post-listed-grip"));

        let number = at(rect.left() + GRIP_W, NUMBER_W);
        ui.interact(number, id.with("number"), Sense::hover()).hint(tr!("post-listed-hint", i = i));
        let mono = carbon::mono(carbon::LABEL);
        let ink = t.text_secondary;
        let galley = ui.painter().layout_no_wrap(format!("[{i}]"), mono, ink);
        carbon::paint_centred(ui.painter(), number.left(), rect.center().y, galley, 0.0, ink);

        ui.add_space(GRIP_W + NUMBER_W);
        self.alias(ui, id, i);
        self.colon(ui, id, i, at(number.right() + ALIAS_W, COLON_W));
        ui.add_space(COLON_W);
        self.series(ui, id, i, rect.right() - ROW_H - number.right() - ALIAS_W - COLON_W);

        let take = at(rect.right() - ROW_H, ROW_H);
        self.drawn.push((format!("take {i}"), take));
        let take = carbon::icon_button_at(ui, take, id.with("take"), Icon::Close);
        if take.hint(tr!("post-listed-take")).clicked() {
            change = Some(Change::Take(i));
        }
        Shown { rect, grip, change }
    }

    /// The field with the alias of an entry.
    fn alias(&mut self, ui: &mut Ui, id: Id, i: usize) {
        // Kept apart while it is written.
        let edit = id.with("alias");
        let is = self.kept.entries[i].alias().to_owned();
        let mut text = ui.data(|d| d.get_temp::<String>(edit)).unwrap_or(is);
        let size = vec2(ALIAS_W, FIELD_H);
        let hint = tr!("common-alias");
        let field = carbon::name_field(ui, &mut text, edit, hint, size, |text| Name::alias(text));
        self.drawn.push((format!("alias {i}"), field.rect));
        if field.has_focus() {
            ui.data_mut(|d| d.insert_temp(edit, text.clone()));
        } else {
            ui.data_mut(|d| d.remove::<String>(edit));
        }
        if field.lost_focus() {
            self.kept.entries[i].call(text.trim());
        }
        field.hint(tr!("post-alias-hint"));
    }

    /// What is between the alias of an entry and its series: that another one is called so too, if
    /// that is so.
    fn colon(&self, ui: &Ui, id: Id, i: usize, rect: Rect) {
        let t = carbon::of(ui);
        if chosen::twice(&self.kept.entries, i) {
            let sign = Rect::from_center_size(rect.center(), Vec2::splat(12.0));
            carbon::paint_warning(ui.painter(), sign, t);
            ui.interact(rect, id.with("twice"), Sense::hover()).hint(tr!("post-alias-twice"));
            return;
        }
        let font = carbon::sans(carbon::BODY);
        let galley = ui.painter().layout_no_wrap(":".to_owned(), font, t.text_secondary);
        let left = rect.center().x - galley.size().x / 2.0;
        carbon::paint_centred(ui.painter(), left, rect.center().y, galley, 0.0, t.text_secondary);
    }

    /// The field with the series of an entry, and the list it opens: searched by typing.
    fn series(&mut self, ui: &mut Ui, id: Id, i: usize, width: f32) {
        let t = carbon::of(ui);
        let font = carbon::sans(carbon::BODY);
        let edit = id.with("series");
        let was = self.kept.entries[i].listed().cloned();
        let shown = match &was {
            Some(one) => {
                let name = Name::plain(one.name.clone());
                let name = name.fitted(ui.ctx(), &font, width - carbon::DROPDOWN_REST);
                name.job(&font, egui::Color32::PLACEHOLDER).into()
            }
            None => {
                let text = RichText::new(tr!("post-pick-series")).color(t.text_placeholder);
                egui::WidgetText::from(text.font(font.clone()))
            }
        };
        let mut open = false;
        let mut new = None;
        let field = carbon::Dropdown::new(edit, shown).width(width).height(FIELD_H);
        let field = field.show_under(
            ui,
            |ui| {
                ui.set_min_width(CHANNELS_W);
                search(ui, edit)
            },
            |ui, (keys, query)| {
                open = true;
                let there = self.offered(ui, edit, i, &query);
                if there.is_empty() {
                    carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, tr!("post-search-none"))));
                }
                let pattern = Pattern::new(&query, false);
                let lit = keys.over(ui, &query, there.len(), Best::First, |_| true);
                typeahead::rows(ui, there.len(), &lit, |ui, k, lit| {
                    let one = &there[k];
                    let name = one.shown();
                    let alias = Some(one.alias.as_str()).filter(|alias| !alias.is_empty());
                    let (kind, marks) =
                        typeahead::found_as(&pattern, alias, &one.name, &name, true);
                    let job = typeahead::job(ui, &name, &marks, carbon::BODY);
                    let kind = (!pattern.is_empty()).then_some(kind);
                    let is = was.as_ref().is_some_and(|was| was.series == one.series);
                    let option = typeahead::entry(ui, job, kind, [is, lit]);
                    self.drawn.push((one.name.clone(), option.rect));
                    if option.clicked() {
                        new = Some(one.clone());
                    }
                });
                if let Some(k) = lit.chosen {
                    new = Some(there[k].clone());
                    ui.close();
                }
            },
        );
        self.drawn.push((format!("series {i}"), field.rect));
        if !open {
            ui.data_mut(|d| {
                d.remove::<String>(edit);
                d.remove::<Offered>(edit);
            });
            typeahead::forget(ui, edit);
        }
        match &was {
            Some(one) => _ = field.hint(one.name.as_str()),
            None => {
                if !open {
                    carbon::mark_invalid(ui, field.rect);
                }
                field.hint(tr!("post-listed-empty-hint"));
            }
        }
        if let Some(new) = new.filter(|new| was.as_ref().map(|was| was.series) != Some(new.series))
        {
            self.kept.entries[i].choose(new);
        }
    }

    /// The series that the search of an open list finds and no other entry has.
    fn offered(&self, ui: &mut Ui, id: Id, i: usize, query: &str) -> Arc<Vec<Listed>> {
        let others = self.kept.entries.iter().enumerate().filter(|(k, _)| *k != i);
        let others: Vec<_> = others.filter_map(|(_, one)| Some(one.listed()?.series)).collect();
        let app = self.app;
        let of = (self.source, app.generation, app.aliases.changes(), query.to_owned(), others);
        let before = ui.data(|d| d.get_temp::<Offered>(id)).filter(|a| a.of == of);
        before.map(|a| a.series).unwrap_or_else(|| {
            let pattern = Pattern::new(&of.3, false);
            let found = |one: &Listed| {
                let alias = Some(one.alias.as_str()).filter(|alias| !alias.is_empty());
                pattern.is_empty() || Name::found(&pattern, alias, &one.name, true)
            };
            let series = Arc::new(app.to_list(self.source, self.setting, &of.4, found));
            ui.data_mut(|d| d.insert_temp(id, Offered { of, series: series.clone() }));
            series
        })
    }
}

/// The search of an open list: what is typed, and the keys that are for the list.
fn search(ui: &mut Ui, id: Id) -> (Keys, String) {
    let mut keys = Keys::take(ui, id);
    let kept = ui.data(|d| d.get_temp::<String>(id));
    let mut query = kept.clone().unwrap_or_default();
    let hint = tr!("post-search-series");
    let search = keys.search(ui, &mut query, "post channels query", hint, 32.0);
    if kept.is_none() {
        // It has just been opened, to be typed in at once.
        search.request_focus();
    }
    ui.data_mut(|d| d.insert_temp(id, query.clone()));
    (keys, query)
}

/// The series that an open list offers, and what it was made for.
#[derive(Clone)]
struct Offered {
    of: (MadeOf, u64, u64, String, Vec<Option<SeriesId>>),
    series: Arc<Vec<Listed>>,
}

/// Follow a row that is dragged: a line is where it would go, and it is there once it is let go of.
fn moved(ui: &mut Ui, id: Id, kept: &Kept, rows: &[Shown]) -> Option<Change> {
    let held = |row: &Shown| row.grip.dragged() || row.grip.drag_stopped();
    let from = rows.iter().position(held)?;
    let p = ui.input(|input| input.pointer.latest_pos())?;
    // It goes before the first one whose middle is below the pointer.
    let to = rows.iter().filter(|row| row.rect.center().y < p.y).count();
    let stays = to == from || to == from + 1;
    if rows[from].grip.drag_stopped() {
        return (!stays).then(|| Change::Move(from, if to > from { to - 1 } else { to }));
    }
    let t = carbon::of(ui);
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    if !stays {
        let y = rows.get(to).map_or_else(|| rows[to - 1].rect.bottom(), |row| row.rect.top());
        let line = rows[from].rect.x_range().shrink(4.0);
        let p = ui.painter();
        p.hline(line, y, Stroke::new(3.0, t.interactive));
        for x in [line.min, line.max] {
            p.circle_filled(Pos2::new(x, y), 4.0, t.interactive);
        }
    }
    let one = &kept.entries[from];
    let name = one.listed().map_or_else(|| Name::alias(one.alias()), Listed::shown);
    let name = Name::plain(format!("[{from}] ")).and(&name);
    let over = egui::LayerId::new(Order::Tooltip, id.with("held"));
    paint_held(ui, &ui.ctx().layer_painter(over), &name, None, p);
    // A long list goes on with it.
    let near =
        Rect::from_center_size(pos2(rows[from].rect.center().x, p.y), vec2(1.0, ROW_H * 2.0));
    ui.scroll_to_rect(near, None);
    None
}

/// What is wrong with the entries, below them.
fn says(ui: &mut Ui, entries: &[Entry]) {
    let numbers = |is: &dyn Fn(usize) -> bool| -> Vec<String> {
        (0..entries.len()).filter(|&i| is(i)).map(|i| format!("[{i}]")).collect()
    };
    let t = carbon::of(ui);
    let line = |ui: &mut Ui, text: String, ink| {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(text).size(carbon::LABEL).color(ink)).wrap());
    };
    let empty = numbers(&|i| entries[i].listed().is_none());
    if !empty.is_empty() {
        let text = tr!("post-listed-empty", n = empty.len(), which = empty.join(", "));
        line(ui, text, t.text_error);
    }
    let twice = numbers(&|i| chosen::twice(entries, i));
    if !twice.is_empty() {
        line(ui, tr!("post-listed-twice", which = twice.join(", ")), t.text_primary);
    }
    ui.add_space(8.0);
}
