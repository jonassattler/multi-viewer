//! The KPIs tab: tables of what KPI scripts make of a series, a group or a file.
//!
//! A result is a row of exactly one table, and to take it out of that is to remove it. The tables
//! are on pages as the plots of the Analysis tab are ([`crate::analysis::layout`]). [`table`] is
//! what is in one, [`paint`] how that is painted, [`charts`] the same as bars and donuts, and [`pane`]
//! a page as it is drawn, with what is done to it with the mouse. [`picture`] is what is copied and saved of it.

pub mod charts;
pub mod paint;
pub mod pane;
pub mod picture;
pub mod settings;
pub mod table;

use std::collections::HashSet;

use egui::Vec2;
use serde_json::Value;
use tsmodel::SeriesInfo;

use crate::analysis::layout::{Holds, Pages, Place, Refused};
use crate::analysis::Act;
use crate::app::App;
use crate::files::{FileId, SeriesKey};
use crate::layout::{Dragged, Item, ItemId};
use crate::names::{Name, Named};
use crate::post::chosen::list_of;
use crate::post::{channel, channel_of, Derived, MadeOf, Order, ScriptKind, ValueKind};
use crate::tab::Tab;
pub use pane::KpiState;
use table::{columns, fits, Given, Path, Role, State, Table, View};

/// How large a page is taken to be before one was drawn.
const ROOM: Vec2 = Vec2::new(1000.0, 700.0);

/// The series of what is dragged.
fn keys_of(pages: &Pages, what: Dragged) -> Vec<SeriesKey> {
    match what {
        Dragged::Series(key) | Dragged::Member(_, key) => vec![key],
        Dragged::Item(id) => pages.item(id).map(|item| item.members.clone()).unwrap_or_default(),
        Dragged::Axis(..) => Vec::new(),
    }
}

/// Whether two series are called the same, and a script that takes one takes the other as well.
pub(crate) fn alike(a: &SeriesInfo, b: &SeriesInfo) -> bool {
    a.name == b.name && ValueKind::of(a.dtype) == ValueKind::of(b.dtype)
}

impl App {
    /// Whether the KPIs tab is open.
    pub fn on_kpis(&self) -> bool {
        self.tab == Tab::Kpi
    }

    /// The results of KPI scripts that are made of something.
    pub fn kpis_of(&self, source: MadeOf) -> impl Iterator<Item = &Derived> {
        let all = self.post.results.iter();
        all.filter(move |d| d.kind == ScriptKind::Kpi && d.source == source)
    }

    pub fn has_kpis(&self, source: MadeOf) -> bool {
        self.kpis_of(source).next().is_some()
    }

    /// Whether some results go into a table with others, by the KPIs there are of them.
    pub(crate) fn go_together(&self, some: &[SeriesKey], others: &[SeriesKey]) -> bool {
        let of = |keys: &[SeriesKey]| {
            let there = keys.iter().filter_map(|key| self.result(key.file)?.kpis());
            columns(there.map(|all| &**all))
        };
        let (some, others) = (of(some), of(others));
        some.is_empty() || others.is_empty() || fits(&some, &others)
    }

    /// Give a new result a row: until its KPIs are there, in a table with one by the same script.
    pub(crate) fn place_kpis(&mut self, key: SeriesKey) {
        let script = |id: FileId| self.result(id).map(|d| d.script.as_str());
        let own = script(key.file);
        let with = |item: &&Item| item.members.iter().any(|k| script(k.file) == own);
        let page = self.kpi.pages.active();
        let into = page.items().into_iter().rfind(with).map(|item| (page.id, item.id));
        let room = self.kpi.room().unwrap_or(ROOM);
        let pages = &mut self.kpi.pages;
        let joined = into.is_some_and(|(page, item)| {
            pages.drop(Dragged::Series(key), page, Place::Join(item), room).is_ok()
        });
        if !joined {
            pages.add(key, room);
        }
    }

    /// The KPIs of a result are there: it goes on where it waited, if they are those of the others
    /// there; or else to the first table it goes with, or into one of its own. `new`, whether these
    /// are the first it has: one that is made again stays where it was put.
    pub(crate) fn settle_kpis(&mut self, key: SeriesKey, new: bool) {
        let pages = &self.kpi.pages;
        let there = pages.all.iter().find_map(|page| Some((page, page.item_of(key)?)));
        let Some((page, id)) = there else { return };
        let others = |id: ItemId| {
            let members = pages.item(id).map(|item| item.members.clone()).unwrap_or_default();
            members.into_iter().filter(|k| *k != key).collect::<Vec<_>>()
        };
        let stays = self.go_together(&[key], &others(id));
        let alone = others(id).is_empty();
        if stays && !(alone && new) {
            return;
        }
        // A table with nothing in it yet is no better than the one it is in.
        let known = |id: ItemId| {
            others(id).iter().any(|k| self.result(k.file).is_some_and(|d| d.kpis().is_some()))
        };
        let goes = |other: &ItemId| {
            *other != id && known(*other) && self.go_together(&[key], &others(*other))
        };
        let into = page.items().into_iter().map(|item| item.id).find(goes);
        let (page, room) = (page.id, self.kpi.room().unwrap_or(ROOM));
        let pages = &mut self.kpi.pages;
        match into {
            Some(into) => {
                let _ = pages.drop(Dragged::Member(id, key), page, Place::Join(into), room);
            }
            None if stays => {}
            None if pages.detach(id, key, room).is_ok() => {}
            None => {
                let open = pages.active().id;
                let new = pages.add_page();
                let _ = pages.drop(Dragged::Member(id, key), new, Place::Anywhere, room);
                pages.open(open);
            }
        }
    }

    /// Remove results, and what was made from them.
    fn remove_kpis_in(&mut self, keys: &[SeriesKey]) {
        let ids: HashSet<FileId> = keys.iter().map(|key| key.file).collect();
        if !ids.is_empty() {
            self.forget(&ids);
        }
    }

    /// Remove all KPIs of something, wherever they are.
    pub(crate) fn remove_kpis(&mut self, source: MadeOf) {
        let keys: Vec<SeriesKey> = self.kpis_of(source).map(Derived::key).collect();
        self.remove_kpis_in(&keys);
    }

    pub(crate) fn remove_table(&mut self, id: ItemId) {
        let keys = keys_of(&self.kpi.pages, Dragged::Item(id));
        self.remove_kpis_in(&keys);
    }

    /// Remove every table on the page that is open.
    pub(crate) fn clear_tables(&mut self) {
        let keys = self.kpi.pages.active().plotted();
        self.remove_kpis_in(&keys);
    }

    pub(crate) fn act_on_tables(&mut self, act: Act) {
        let room = self.kpi.room().unwrap_or(ROOM);
        match act {
            Act::Add => _ = self.kpi.pages.add_page(),
            Act::Open(id) => self.kpi.pages.open(id),
            Act::Close(id) => {
                let keys = self.kpi.pages.page(id).map(|page| page.plotted()).unwrap_or_default();
                self.remove_kpis_in(&keys);
                self.kpi.pages.remove_page(id);
            }
            Act::Rename(id, name) => self.kpi.pages.rename(id, &name),
            Act::Move(id, to) => self.kpi.pages.move_page(id, to),
            Act::Put(what, page, place) => {
                let keys = match what {
                    Dragged::Series(key)
                        if self.tree.drag_keys.len() > 1 && self.tree.drag_keys.contains(&key) =>
                    {
                        self.tree.drag_keys.clone()
                    }
                    _ => Vec::new(),
                };
                if !keys.is_empty() {
                    for key in keys {
                        let one = Dragged::Series(key);
                        let done = match self.refuses(one, place) {
                            Some(why) => Err(why),
                            None => self.kpi.put(one, page, place, room),
                        };
                        if let Err(why) = done {
                            self.notify(why.says(Holds::Tables), false);
                        }
                    }
                    self.tree.drag_keys.clear();
                    return;
                }
                let done = match self.refuses(what, place) {
                    Some(why) => Err(why),
                    None => self.kpi.put(what, page, place, room),
                };
                if let Err(why) = done {
                    self.notify(why.says(Holds::Tables), false);
                }
            }
            Act::Order(id, to) => self.kpi.pages.reorder(id, to),
            // Tables have no axes.
            Act::Link(..) | Act::Arrange(..) | Act::Log(..) => {}
        }
    }

    fn refuses(&self, what: Dragged, place: Place) -> Option<Refused> {
        let Place::Join(onto) = place else { return None };
        self.kept_apart(&self.kpi.pages, what, onto)
    }

    /// Why what is dragged cannot go into a table, if that is because of its KPIs.
    pub(crate) fn kept_apart(&self, pages: &Pages, what: Dragged, onto: ItemId) -> Option<Refused> {
        let [some, others] = [what, Dragged::Item(onto)].map(|what| keys_of(pages, what));
        (!self.go_together(&some, &others)).then_some(Refused::Incompatible)
    }

    // --- what a table is made of ---------------------------------------------------------------

    /// The key a row's colour is kept under: the first of a series is in the colour that has in the
    /// Time Series tab, and any other in one of its own.
    pub(crate) fn colour_key(&self, d: &Derived) -> SeriesKey {
        match d.source.series() {
            Some(key) if self.kpis_of(d.source).next().is_some_and(|first| first.id == d.id) => key,
            _ => d.key(),
        }
    }

    /// The keys of all rows' colours.
    pub(crate) fn kpi_colours(&self) -> Vec<SeriesKey> {
        let all = self.post.results.iter().filter(|d| d.kind == ScriptKind::Kpi);
        all.map(|d| self.colour_key(d)).collect()
    }

    /// Where a result is from: its file, the groups in that, its series, what was made of that
    /// before, and its script. Each by its alias, if it has one.
    fn way_to(&self, d: &Derived) -> Path {
        let called = |of: Named, name: String| {
            self.aliases.of(of).map_or_else(|| Name::plain(name), Name::alias)
        };
        let made =
            |d: &Derived| self.marked_if_ai(d.key(), called(Named::Series(d.key()), d.label()));
        let root = self.root_of(d.source);
        let mut path = vec![(
            Role::File,
            called(Named::File(root.file()), self.plain_name(MadeOf::File(root.file()))),
        )];
        let groups = self.groups_of(d.source).into_iter().enumerate();
        path.extend(groups.map(|(i, group)| (Role::Group(i), Name::from(group))));
        if let MadeOf::Series(key) = root {
            path.push((Role::Series, called(Named::Series(key), self.plain_name(root))));
        }
        let mut before = Vec::new();
        let mut source = d.source;
        while let Some(d) = self.result(source.file()) {
            before.push(made(d));
            source = d.source;
        }
        path.extend(before.into_iter().rev().enumerate().map(|(i, name)| (Role::Made(i), name)));
        path.push((Role::Script, made(d)));
        path
    }

    /// How far a result is.
    pub(crate) fn state_of(&self, d: &Derived) -> State {
        match &d.failure {
            Some(failure) if !d.busy() => State::Failed(failure.text.clone()),
            _ if d.keeps_waiting() || d.kpis().is_none() => State::Waits,
            _ => State::Ready,
        }
    }

    pub(crate) fn row_colours(&self, d: &Derived) -> [egui::Color32; 2] {
        let key = self.colour_key(d);
        [false, true].map(|dark| self.colour_in(key, dark))
    }

    /// A table as it is shown.
    pub fn kpi_table(&self, item: &Item, view: &View) -> Table {
        let given = item.members.iter().filter_map(|key| {
            let d = self.result(key.file)?;
            Some(Given {
                id: d.id,
                path: self.way_to(d),
                kpis: d.kpis().cloned(),
                state: self.state_of(d),
                colours: self.row_colours(d),
                ai: self.is_by_ai(d.id),
            })
        });
        let percent = self.settings.relative_percent;
        Table::of(given.collect(), view, |unit| self.unit_shown(unit), percent)
    }

    /// The colours, on light and on dark, of the KPIs of a table where each has one.
    pub(crate) fn column_colours(&self, column: usize) -> [egui::Color32; 2] {
        [false, true].map(|dark| plotcore_egui::colour(self.palette_colour_in(column, dark)))
    }

    // --- the same for others -------------------------------------------------------------------

    /// What a script can be run on just as on `source`: the series of that name in every file that
    /// is open, the groups beside a group, and the other files.
    pub fn others_like(&self, source: MadeOf) -> Vec<MadeOf> {
        let mut out: Vec<MadeOf> = match source {
            MadeOf::Series(key) => {
                let Some(is) = self.file(key.file).and_then(|_| self.info(key)) else {
                    return Vec::new();
                };
                let of = |file: FileId| {
                    let all = self.dataset(file).into_iter().flat_map(|ds| &ds.series);
                    let same = all.filter(|s| alike(s, is));
                    let same = same.map(|s| MadeOf::Series(SeriesKey { file, series: s.id }));
                    same.collect::<Vec<_>>()
                };
                self.files.iter().flat_map(|f| of(f.id)).collect()
            }
            MadeOf::Group(file, group) => {
                let Some(ds) = self.dataset(file) else { return Vec::new() };
                let parent = ds.group(group).and_then(|g| g.parent);
                let beside = ds.groups.iter().filter(|g| g.parent == parent);
                beside.map(|g| MadeOf::Group(file, g.id)).collect()
            }
            MadeOf::File(_) => self.files.iter().map(|f| MadeOf::File(f.id)).collect(),
        };
        out.retain(|other| *other != source && self.can_process(*other));
        out
    }

    /// What is ordered of `source`, for all that is like it too: with the same settings, but where
    /// one names a series, that beside each of them.
    pub fn orders_for_all(&self, order: &Order) -> Vec<Order> {
        self.orders_beside(order, self.others_like(order.source))
    }

    /// The same for some others.
    pub fn orders_beside(&self, order: &Order, others: Vec<MadeOf>) -> Vec<Order> {
        let others = others.into_iter().filter(|other| self.can_process(*other));
        let others = others.map(|other| {
            let settings = order.settings.iter().filter_map(|(name, value)| {
                if let Some(all) = list_of(value) {
                    return Some((name.clone(), self.list_beside(order, &all, other)?));
                }
                let value = match channel_of(value) {
                    Some(series) => {
                        let key = SeriesKey { file: self.root(order.source.file()), series };
                        self.like_beside(key, other)?
                    }
                    None => value.clone(),
                };
                Some((name.clone(), value))
            });
            Order { source: other, settings: settings.collect(), ..order.clone() }
        });
        std::iter::once(order.clone()).chain(others).collect()
    }

    /// The series called as `key` is that is the nearest to something, for a setting that names it.
    fn like_beside(&self, key: SeriesKey, source: MadeOf) -> Option<Value> {
        let is = self.info(key)?;
        let ds = self.dataset(source.file())?;
        let same = ds.series.iter().filter(|s| alike(s, is));
        let found = self.nearest(source, same.map(|s| s.id))?;
        Some(channel(found, &ds.series(found)?.name))
    }
}
