//! What the Analysis tab holds, apart from how it is drawn: pages, each a tree of plots and groups
//! of them that are beside one another or one below the other, and the moves a drag can make in
//! it. The KPIs tab has pages of the same kind, with tables in the place of the plots: a table is
//! an item, and its rows are the members of that.
//!
//! A tree is kept as simple as it can be: no split has one part, or a part that is split the same
//! way as it is. A series is at most once on a page, but can be on several.

use egui::{Pos2, Rect, Vec2};

use crate::carbon;
use crate::files::{FileId, SeriesKey};
use crate::i18n::{self, Lang, Locale};
use crate::layout::{Arrangement, Dragged, Item, ItemId};
use crate::tr;

pub type PageId = u64;

/// Splits in one another, plots on a page, and how small a plot may be: smaller, there is nothing
/// to be read off it.
pub const DEEPEST: usize = 4;
pub const MOST: usize = 16;
pub const LEAST: Vec2 = Vec2::new(220.0, 160.0);
/// What is between two of them.
pub const GAP: f32 = 9.0;

/// What is on the pages of a tab. The items of each, and those of the time series, have no number in
/// common: one says which of them it is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Holds {
    #[default]
    Plots,
    Tables,
}

impl Holds {
    /// The number before that of its first item.
    pub(crate) const fn first(self) -> ItemId {
        match self {
            Holds::Plots => crate::layout::ANALYSIS_ITEMS,
            Holds::Tables => crate::layout::ANALYSIS_ITEMS << 1,
        }
    }

    /// What a page is called, before its number.
    fn page(self) -> &'static str {
        match self {
            Holds::Plots => tr!("chrome-tab-analysis"),
            Holds::Tables => tr!("chrome-tab-kpis"),
        }
    }

    /// Which it is, for the texts that say it.
    pub fn key(self) -> &'static str {
        match self {
            Holds::Plots => "plots",
            Holds::Tables => "tables",
        }
    }
}

/// Whether an item is on a page of the Analysis tab, and not one of the plots over time.
pub fn is_here(id: ItemId) -> bool {
    (Holds::Plots.first()..Holds::Tables.first()).contains(&id)
}

/// Whether it is a table of the KPIs tab.
pub fn is_table(id: ItemId) -> bool {
    id >= Holds::Tables.first()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

    /// Whether what is put at this side is over or under the rest, not beside it.
    fn is_down(self) -> bool {
        matches!(self, Side::Top | Side::Bottom)
    }

    fn is_first(self) -> bool {
        matches!(self, Side::Left | Side::Top)
    }

    /// The part of `rect` at this side that is `share` of it.
    pub fn of(self, rect: Rect, share: f32) -> Rect {
        let by = rect.size() * share;
        match self {
            Side::Left => rect.with_max_x(rect.left() + by.x),
            Side::Right => rect.with_min_x(rect.right() - by.x),
            Side::Top => rect.with_max_y(rect.top() + by.y),
            Side::Bottom => rect.with_min_y(rect.bottom() - by.y),
        }
    }
}

/// Where on a page something is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Beside a plot, which gives half of its room.
    Beside(ItemId, Side),
    /// On a plot, to be one group with it.
    Join(ItemId),
    /// On the plot area: the same as joining it.
    JoinPlot(ItemId),
    /// On a y axis: join, and put the curves on that axis.
    JoinAxis { item: ItemId, onto: Option<crate::files::SeriesKey>, side: crate::layout::AxisSide },
    /// Beside everything there is.
    Edge(Side),
    /// Wherever there is the most room.
    Anywhere,
}

/// Why something cannot be where it was to be put.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It would be where it is, or is gone.
    Same,
    /// The page has the series already.
    There,
    TooMany,
    TooDeep,
    TooSmall,
    /// Two tables have KPIs that the other one has not, or a KPI in units that do not convert.
    Incompatible,
}

impl Refused {
    pub fn says(self, of: Holds) -> String {
        match self {
            Refused::Same => tr!("analysis-refused-same").into(),
            Refused::There => tr!("analysis-refused-there").into(),
            Refused::TooMany => {
                tr!("analysis-refused-many", most = MOST, holds = of.key())
            }
            Refused::TooDeep => tr!("analysis-refused-deep").into(),
            Refused::TooSmall => tr!("analysis-refused-small", holds = of.key()),
            Refused::Incompatible => tr!("analysis-refused-kpis").into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Plot(Item),
    Split(Split),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    /// One part below the other, and not beside it.
    pub down: bool,
    /// Each with its share of the room; together they are 1.
    pub parts: Vec<(f32, Cell)>,
}

/// What is between two parts of a split, and is dragged to give one of them more: which split,
/// by the way to it from the top, and after which of its parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    pub way: Vec<usize>,
    pub after: usize,
    pub down: bool,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub id: PageId,
    pub name: String,
    pub root: Option<Cell>,
    /// Plots over the same x are moved and zoomed together.
    pub linked: bool,
}

#[derive(Clone, Debug)]
pub struct Pages {
    pub all: Vec<Page>,
    pub holds: Holds,
    active: PageId,
    next_page: PageId,
    next_item: ItemId,
}

impl Default for Pages {
    fn default() -> Pages {
        Pages::new(Holds::Plots)
    }
}

// --- a tree --------------------------------------------------------------------------------------

/// Where so many parts of a room are along it, with the gaps between them.
fn along(room: f32, shares: impl Iterator<Item = f32> + Clone) -> Vec<(f32, f32)> {
    let n = shares.clone().count();
    let free = (room - GAP * n.saturating_sub(1) as f32).max(0.0);
    let mut from = 0.0;
    let part = |share: f32| {
        let long = free * share;
        let at = (from, from + long);
        from += long + GAP;
        at
    };
    shares.map(part).collect()
}

impl Split {
    /// As it is after a change: without parts that are a split the same way, their parts instead,
    /// and with shares that are 1 together.
    fn simple(mut self) -> Option<Cell> {
        let mut parts = Vec::with_capacity(self.parts.len());
        for (share, cell) in self.parts {
            match cell {
                Cell::Split(of) if of.down == self.down => {
                    parts.extend(of.parts.into_iter().map(|(part, cell)| (share * part, cell)));
                }
                cell => parts.push((share, cell)),
            }
        }
        let all: f32 = parts.iter().map(|(share, _)| share).sum();
        for (share, _) in &mut parts {
            *share /= all;
        }
        self.parts = parts;
        match self.parts.len() {
            0 => None,
            1 => self.parts.pop().map(|(_, cell)| cell),
            _ => Some(Cell::Split(self)),
        }
    }
}

impl Cell {
    fn each<'a>(&'a self, out: &mut Vec<&'a Item>) {
        match self {
            Cell::Plot(item) => out.push(item),
            Cell::Split(split) => split.parts.iter().for_each(|(_, cell)| cell.each(out)),
        }
    }

    /// Put items where others are: `after` where those of `before` are now.
    fn put(&mut self, before: &mut Vec<ItemId>, after: &mut Vec<Item>) {
        match self {
            Cell::Plot(item) => {
                if let Some(n) = before.iter().position(|id| *id == item.id) {
                    before.swap_remove(n);
                    *item = after.swap_remove(n);
                }
            }
            Cell::Split(split) => {
                split.parts.iter_mut().for_each(|(_, cell)| cell.put(before, after));
            }
        }
    }

    fn find(&mut self, id: ItemId) -> Option<&mut Item> {
        match self {
            Cell::Plot(item) => (item.id == id).then_some(item),
            Cell::Split(split) => split.parts.iter_mut().find_map(|(_, cell)| cell.find(id)),
        }
    }

    /// Without the plots that `change` leaves nothing of.
    fn filtered(self, change: &mut impl FnMut(&mut Item)) -> Option<Cell> {
        match self {
            Cell::Plot(mut item) => {
                change(&mut item);
                (!item.members.is_empty()).then_some(Cell::Plot(item))
            }
            Cell::Split(split) => {
                let part = |(share, cell): (f32, Cell)| Some((share, cell.filtered(change)?));
                let parts = split.parts.into_iter().filter_map(part).collect();
                Split { parts, ..split }.simple()
            }
        }
    }

    /// With something beside one of its plots, which gives half of its room.
    fn beside(self, id: ItemId, side: Side, new: &mut Option<Item>) -> Cell {
        match self {
            Cell::Plot(item) if item.id == id => match new.take() {
                Some(new) => pair(Cell::Plot(item), side, new, 0.5),
                None => Cell::Plot(item),
            },
            Cell::Plot(item) => Cell::Plot(item),
            Cell::Split(split) => {
                let part = |(share, cell): (f32, Cell)| (share, cell.beside(id, side, new));
                let parts = split.parts.into_iter().map(part).collect();
                let split = Split { parts, ..split };
                split.simple().expect("it has as many parts as before, or more")
            }
        }
    }

    /// How many splits are in one another.
    fn deep(&self) -> usize {
        match self {
            Cell::Plot(_) => 0,
            Cell::Split(split) => {
                1 + split.parts.iter().map(|(_, cell)| cell.deep()).max().unwrap_or(0)
            }
        }
    }

    /// The least room everything in it has enough of.
    fn least(&self) -> Vec2 {
        let Cell::Split(split) = self else { return LEAST };
        let gaps = GAP * split.parts.len().saturating_sub(1) as f32;
        let parts = split.parts.iter().map(|(_, cell)| cell.least());
        let all = parts.fold(Vec2::ZERO, |all, one| match split.down {
            true => Vec2::new(all.x.max(one.x), all.y + one.y),
            false => Vec2::new(all.x + one.x, all.y.max(one.y)),
        });
        all + if split.down { Vec2::new(0.0, gaps) } else { Vec2::new(gaps, 0.0) }
    }

    /// Give every part as much as it needs at the least, from those that have more, where there is
    /// that much.
    fn give_enough(&mut self, room: Vec2) {
        let Cell::Split(split) = self else { return };
        let axis = usize::from(split.down);
        let free = room[axis] - GAP * (split.parts.len() - 1) as f32;
        let least: Vec<f32> = split.parts.iter().map(|(_, cell)| cell.least()[axis]).collect();
        // Those that get the least they need are out of it, and the others share what is left as
        // they did: which can be too little for another one then.
        let mut fixed = vec![false; least.len()];
        while least.iter().sum::<f32>() <= free {
            let short = |i: &usize| !fixed[*i] && split.parts[*i].0 * free < least[*i];
            let Some(i) = (0..least.len()).find(short) else { break };
            fixed[i] = true;
            let taken: f32 = least.iter().zip(&fixed).filter(|(_, f)| **f).map(|(l, _)| l).sum();
            let rest: f32 =
                split.parts.iter().zip(&fixed).filter(|(_, f)| !**f).map(|((s, _), _)| s).sum();
            for (((share, _), least), fixed) in split.parts.iter_mut().zip(&least).zip(&fixed) {
                *share = match fixed {
                    // A hair more, for what is lost in reckoning.
                    true => least / free * (1.0 + 1e-6),
                    false => *share / rest * (1.0 - taken / free),
                };
            }
        }
        let parts = along(room[axis], split.parts.iter().map(|(share, _)| *share));
        for ((_, cell), (from, to)) in split.parts.iter_mut().zip(parts) {
            let mut size = room;
            size[axis] = to - from;
            cell.give_enough(size);
        }
    }

    /// Where its plots are in `room`, and what is between them.
    fn lay(
        &self,
        room: Rect,
        way: &mut Vec<usize>,
        plots: &mut Vec<(ItemId, Rect)>,
        dividers: &mut Vec<Divider>,
    ) {
        let split = match self {
            Cell::Plot(item) => return plots.push((item.id, room)),
            Cell::Split(split) => split,
        };
        let long = if split.down { room.height() } else { room.width() };
        let parts = along(long, split.parts.iter().map(|(share, _)| *share));
        let piece = |from: f32, to: f32| match split.down {
            true => Rect::from_x_y_ranges(room.x_range(), room.top() + from..=room.top() + to),
            false => Rect::from_x_y_ranges(room.left() + from..=room.left() + to, room.y_range()),
        };
        for (i, ((_, cell), (from, to))) in split.parts.iter().zip(&parts).enumerate() {
            if let Some((next, _)) = parts.get(i + 1) {
                let rect = piece(*to, *next);
                dividers.push(Divider { way: way.clone(), after: i, down: split.down, rect });
            }
            way.push(i);
            cell.lay(piece(*from, *to), way, plots, dividers);
            way.pop();
        }
    }
}

/// Two beside each other, the new one at that side with that share.
fn pair(old: Cell, side: Side, new: Item, share: f32) -> Cell {
    let (old, new) = ((1.0 - share, old), (share, Cell::Plot(new)));
    let parts = if side.is_first() { vec![new, old] } else { vec![old, new] };
    Split { down: side.is_down(), parts }.simple().expect("there are two parts")
}

impl Page {
    /// Its plots, from the left to the right and from the top down.
    pub fn items(&self) -> Vec<&Item> {
        let mut out = Vec::new();
        if let Some(root) = &self.root {
            root.each(&mut out);
        }
        out
    }

    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.items().into_iter().find(|item| item.id == id)
    }

    pub fn item_mut(&mut self, id: ItemId) -> Option<&mut Item> {
        self.root.as_mut()?.find(id)
    }

    pub fn item_of(&self, key: SeriesKey) -> Option<ItemId> {
        self.items().into_iter().find(|item| item.members.contains(&key)).map(|item| item.id)
    }

    pub fn contains(&self, key: SeriesKey) -> bool {
        self.item_of(key).is_some()
    }

    pub fn plotted(&self) -> Vec<SeriesKey> {
        self.items().into_iter().flat_map(|item| item.members.iter().copied()).collect()
    }

    /// Its plots as somebody reads the page: a row after the other, each from the left to the right.
    pub fn read(&self) -> Vec<&Item> {
        let (mut at, _) = self.lay(Rect::from_min_size(Pos2::ZERO, Vec2::splat(1000.0)));
        at.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
        // Beside one another are those that begin about as far down as the first of them.
        let mut row = (0, f32::NEG_INFINITY);
        let mut rows: Vec<(usize, f32, ItemId)> = Vec::new();
        for (id, rect) in at {
            if rect.top() > row.1 + 50.0 {
                row = (row.0 + 1, rect.top());
            }
            rows.push((row.0, rect.left(), id));
        }
        rows.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        rows.into_iter().filter_map(|(.., id)| self.item(id)).collect()
    }

    /// Have a plot be the one at that place, as the page is read. The places stay as they are, and
    /// the others move up.
    fn reorder(&mut self, id: ItemId, to: usize) {
        let before: Vec<Item> = self.read().into_iter().cloned().collect();
        let Some(from) = before.iter().position(|item| item.id == id) else { return };
        let mut after = before.clone();
        let item = after.remove(from);
        after.insert(to.min(after.len()), item);
        let mut places: Vec<ItemId> = before.iter().map(|item| item.id).collect();
        if let Some(root) = &mut self.root {
            root.put(&mut places, &mut after);
        }
    }

    /// Where its plots are in `room`, each with as much of it as it needs, and what is between
    /// them.
    pub fn lay(&self, room: Rect) -> (Vec<(ItemId, Rect)>, Vec<Divider>) {
        let (mut plots, mut dividers) = (Vec::new(), Vec::new());
        if let Some(mut root) = self.root.clone() {
            root.give_enough(room.size());
            root.lay(room, &mut Vec::new(), &mut plots, &mut dividers);
        }
        (plots, dividers)
    }

    /// Give the part before a divider so many points more, as far as there is enough of the one
    /// after it, and of the first.
    pub fn move_divider(&mut self, divider: &Divider, by: f32, room: Rect) {
        let Some(mut cell) = self.root.as_mut() else { return };
        cell.give_enough(room.size());
        let mut size = room.size();
        for &i in &divider.way {
            let Cell::Split(split) = cell else { return };
            let long = if split.down { &mut size.y } else { &mut size.x };
            let parts = along(*long, split.parts.iter().map(|(share, _)| *share));
            let Some((from, to)) = parts.get(i) else { return };
            *long = to - from;
            cell = &mut split.parts[i].1;
        }
        let Cell::Split(split) = cell else { return };
        let i = divider.after;
        if i + 1 >= split.parts.len() {
            return;
        }
        let (long, axis) = if split.down { (size.y, 1) } else { (size.x, 0) };
        let free = long - GAP * (split.parts.len() - 1) as f32;
        let least = [i, i + 1].map(|i| split.parts[i].1.least()[axis] / free);
        let both = split.parts[i].0 + split.parts[i + 1].0;
        // Where there is not enough for both, nothing moves.
        if free <= 0.0 || least[0] + least[1] > both {
            return;
        }
        let first = carbon::between(split.parts[i].0 + by / free, least[0], both - least[1]);
        (split.parts[i].0, split.parts[i + 1].0) = (first, both - first);
    }

    /// Give all parts of every split the same room.
    pub fn equalize(&mut self) {
        fn even(cell: &mut Cell) {
            if let Cell::Split(split) = cell {
                let each = 1.0 / split.parts.len() as f32;
                for (share, cell) in &mut split.parts {
                    *share = each;
                    even(cell);
                }
            }
        }
        if let Some(root) = &mut self.root {
            even(root);
        }
    }

    fn change(&mut self, mut change: impl FnMut(&mut Item)) {
        self.root = self.root.take().and_then(|root| {
            root.filtered(&mut |item| {
                change(item);
                item.tidy();
            })
        });
    }

    /// Whether a page of that size has room for what is on it, once each has as much as it needs.
    fn fits(&self, room: Vec2) -> Result<(), Refused> {
        let Some(root) = &self.root else { return Ok(()) };
        if self.items().len() > MOST {
            return Err(Refused::TooMany);
        }
        if root.deep() > DEEPEST {
            return Err(Refused::TooDeep);
        }
        let (plots, _) = self.lay(Rect::from_min_size(Pos2::ZERO, room));
        // One alone is as large as the page, whatever that is.
        let small = |(_, rect): &(ItemId, Rect)| {
            rect.width() + 0.5 < LEAST.x || rect.height() + 0.5 < LEAST.y
        };
        match plots.len() > 1 && plots.iter().any(small) {
            true => Err(Refused::TooSmall),
            false => Ok(()),
        }
    }

    /// Put an item where the most room is, if there is enough.
    fn put_anywhere(&self, item: &Item, room: Vec2) -> Result<Page, Refused> {
        let mut page = self.clone();
        if page.root.is_none() {
            page.root = Some(Cell::Plot(item.clone()));
            return Ok(page);
        }
        let (mut plots, _) = self.lay(Rect::from_min_size(Pos2::ZERO, room));
        plots.sort_by(|(_, a), (_, b)| b.area().total_cmp(&a.area()));
        let mut why = Refused::TooSmall;
        for (id, rect) in plots {
            // Along the side of which there is more than a plot needs, the other if that is not
            // enough.
            let spare = rect.size() / LEAST;
            let sides = match spare.x > spare.y {
                true => [Side::Right, Side::Bottom],
                false => [Side::Bottom, Side::Right],
            };
            for side in sides {
                let mut page = self.clone();
                let mut new = Some(item.clone());
                page.root = page.root.take().map(|root| root.beside(id, side, &mut new));
                match page.fits(room) {
                    Ok(()) => return Ok(page),
                    Err(e) => why = e,
                }
            }
        }
        Err(why)
    }
}

// --- the pages -----------------------------------------------------------------------------------

impl Pages {
    /// One page, with nothing on it.
    pub fn new(holds: Holds) -> Pages {
        let next_item = holds.first();
        let mut pages = Pages { all: Vec::new(), holds, active: 0, next_page: 0, next_item };
        pages.add_page();
        pages
    }

    /// Name the pages in the language that is spoken now that have the name they began with in the one
    /// before. Those that somebody named stay.
    pub fn renamed(&mut self, before: Lang) {
        let was = i18n::with(Locale { lang: before, ..Locale::ENGLISH }, || self.holds.page());
        for page in &mut self.all {
            let number = page.name.strip_prefix(was).and_then(|n| n.strip_prefix(' '));
            if let Some(number) = number.filter(|n| n.chars().all(|c| c.is_ascii_digit())) {
                page.name = format!("{} {number}", self.holds.page());
            }
        }
    }

    pub fn active(&self) -> &Page {
        self.page(self.active).unwrap_or(&self.all[0])
    }

    pub fn active_mut(&mut self) -> &mut Page {
        let i = self.all.iter().position(|page| page.id == self.active).unwrap_or(0);
        &mut self.all[i]
    }

    pub fn open(&mut self, id: PageId) {
        if self.page(id).is_some() {
            self.active = id;
        }
    }

    pub fn page(&self, id: PageId) -> Option<&Page> {
        self.all.iter().find(|page| page.id == id)
    }

    pub fn page_mut(&mut self, id: PageId) -> Option<&mut Page> {
        self.all.iter_mut().find(|page| page.id == id)
    }

    /// The page an item is on.
    pub fn page_of(&self, id: ItemId) -> Option<&Page> {
        self.all.iter().find(|page| page.item(id).is_some())
    }

    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.all.iter().find_map(|page| page.item(id))
    }

    pub fn item_mut(&mut self, id: ItemId) -> Option<&mut Item> {
        self.all.iter_mut().find_map(|page| page.item_mut(id))
    }

    /// Whether a series is on any of them.
    pub fn contains(&self, key: SeriesKey) -> bool {
        self.all.iter().any(|page| page.contains(key))
    }

    /// Every series there is on any page, each once.
    pub fn plotted(&self) -> Vec<SeriesKey> {
        let mut out: Vec<SeriesKey> = Vec::new();
        for key in self.all.iter().flat_map(Page::plotted) {
            if !out.contains(&key) {
                out.push(key);
            }
        }
        out
    }

    /// A new page after the others, which is the one that is open then.
    pub fn add_page(&mut self) -> PageId {
        self.next_page += 1;
        let id = self.next_page;
        let free = |name: &String| self.all.iter().all(|page| page.name != *name);
        let name =
            (1..).map(|n| format!("{} {n}", self.holds.page())).find(free).unwrap_or_default();
        self.all.push(Page { id, name, root: None, linked: true });
        self.active = id;
        id
    }

    /// Take a page away with what is on it. There is always one: the last is empty then.
    pub fn remove_page(&mut self, id: PageId) {
        let Some(at) = self.all.iter().position(|page| page.id == id) else { return };
        self.all.remove(at);
        if self.all.is_empty() {
            self.add_page();
        } else if self.active == id {
            self.active = self.all[at.min(self.all.len() - 1)].id;
        }
    }

    pub fn rename(&mut self, id: PageId, name: &str) {
        let name = name.trim();
        if let Some(page) = self.page_mut(id).filter(|_| !name.is_empty()) {
            page.name = name.to_owned();
        }
    }

    /// Have a page be the one at that place.
    pub fn move_page(&mut self, id: PageId, to: usize) {
        if let Some(from) = self.all.iter().position(|page| page.id == id) {
            let page = self.all.remove(from);
            self.all.insert(to.min(self.all.len()), page);
        }
    }

    fn new_item(&mut self, members: Vec<SeriesKey>) -> Item {
        self.next_item += 1;
        Item::new(self.next_item, members)
    }

    /// Plot a series on the open page, of that size, or on a new one if that is full. The item it
    /// is in.
    pub fn add(&mut self, key: SeriesKey, room: Vec2) -> ItemId {
        self.add_group(&[key], room).or_else(|| self.active().item_of(key)).unwrap_or_default()
    }

    /// The same of several series in one group; those that are there already stay where they are.
    pub fn add_group(&mut self, keys: &[SeriesKey], room: Vec2) -> Option<ItemId> {
        let mut new: Vec<SeriesKey> = Vec::new();
        for &key in keys {
            if !self.active().contains(key) && !new.contains(&key) {
                new.push(key);
            }
        }
        if new.is_empty() {
            return None;
        }
        let item = self.new_item(new);
        if self.active().put_anywhere(&item, room).is_err() {
            self.add_page();
        }
        if let Ok(page) = self.active().put_anywhere(&item, room) {
            *self.active_mut() = page;
        }
        Some(item.id)
    }

    /// Take a series off the open page.
    pub fn remove(&mut self, key: SeriesKey) {
        self.active_mut().change(|item| item.members.retain(|k| *k != key));
    }

    /// Take a series off every page.
    pub(crate) fn take_off(&mut self, key: SeriesKey) {
        for page in &mut self.all {
            page.change(|item| item.members.retain(|k| *k != key));
        }
    }

    pub fn remove_item(&mut self, id: ItemId) {
        for page in &mut self.all {
            page.change(|item| {
                if item.id == id {
                    item.members.clear();
                }
            });
        }
    }

    pub fn remove_file(&mut self, file: FileId) {
        for page in &mut self.all {
            page.change(|item| item.members.retain(|key| key.file != file));
        }
    }

    /// Take one plot out of its group, to be right below it, or wherever there is room.
    pub fn detach(&mut self, id: ItemId, key: SeriesKey, room: Vec2) -> Result<ItemId, Refused> {
        let Some(page) = self.page_of(id).map(|page| page.id) else { return Err(Refused::Same) };
        let what = Dragged::Member(id, key);
        self.drop(what, page, Place::Beside(id, Side::Bottom), room)
            .or_else(|_| self.drop(what, page, Place::Beside(id, Side::Right), room))
            .or_else(|_| self.drop(what, page, Place::Anywhere, room))
    }

    /// How a group is arranged that dropping this onto a plot makes: as the group that is dropped, or
    /// as `usual`. None where it is dropped onto a group, which stays as it is.
    pub(super) fn arrangement_joined(
        &self,
        dragged: Dragged,
        onto: ItemId,
        usual: Arrangement,
    ) -> Option<Arrangement> {
        self.item(onto).filter(|item| !item.is_group())?;
        let moved = match dragged {
            Dragged::Item(id) => self.item(id).filter(|item| item.is_group()),
            Dragged::Member(..) | Dragged::Series(_) | Dragged::Axis(..) => None,
        };
        Some(moved.map_or(usual, |item| item.arrangement))
    }

    /// Put what is dragged on a page of that size; the item it is in then. Nothing is changed when
    /// it is refused.
    pub fn drop(
        &mut self,
        dragged: Dragged,
        to: PageId,
        place: Place,
        room: Vec2,
    ) -> Result<ItemId, Refused> {
        let (pages, id) = self.dropped(dragged, to, place, room)?;
        *self = pages;
        Ok(id)
    }

    /// Everything as it would be then.
    pub fn dropped(
        &self,
        dragged: Dragged,
        to: PageId,
        place: Place,
        room: Vec2,
    ) -> Result<(Pages, ItemId), Refused> {
        let mut next = self.clone();
        let page = self.page(to).ok_or(Refused::Same)?;
        // A series that is on the page moves as its plot does, and the only one of a plot is it.
        let dragged = match dragged {
            Dragged::Series(key) => {
                page.item_of(key).map_or(dragged, |id| Dragged::Member(id, key))
            }
            other => other,
        };
        let alone = |id| self.item(id).is_some_and(|item| !item.is_group());
        let (moving, from) = match dragged {
            Dragged::Series(key) => (next.new_item(vec![key]), None),
            Dragged::Member(id, key) if !alone(id) => {
                let item = self.item(id).ok_or(Refused::Same)?;
                if !item.members.contains(&key) {
                    return Err(Refused::Same);
                }
                (next.new_item(vec![key]), Some(id))
            }
            Dragged::Item(id) | Dragged::Member(id, _) => {
                (self.item(id).ok_or(Refused::Same)?.clone(), Some(id))
            }
            Dragged::Axis(id, key) => {
                let item = self.item(id).ok_or(Refused::Same)?;
                let keys = item.keys_on_axis(key);
                if keys.is_empty() {
                    return Err(Refused::Same);
                }
                (next.new_item(keys), Some(id))
            }
        };
        if matches!(dragged, Dragged::Axis(..))
            && !matches!(place, Place::JoinAxis { item, .. } if from == Some(item))
        {
            return Err(Refused::Same);
        }
        let source = from.and_then(|id| self.page_of(id)).map(|page| page.id);
        let whole = from == Some(moving.id);
        match place {
            Place::Join(id) | Place::JoinPlot(id) if from == Some(id) => return Err(Refused::Same),
            Place::JoinAxis { item, .. } if from == Some(item) && whole => {
                return Err(Refused::Same)
            }
            Place::Beside(id, _) if from == Some(id) && whole => return Err(Refused::Same),
            Place::Anywhere if source == Some(to) && whole => return Err(Refused::Same),
            _ => {}
        }
        if source != Some(to) && moving.members.iter().any(|key| page.contains(*key)) {
            return Err(Refused::There);
        }
        // It is gone from where it was first: what is left there has its room.
        let stay = matches!(place, Place::JoinAxis { item, .. } if from == Some(item));
        for page in &mut next.all {
            page.change(|item| {
                if Some(item.id) == from && !stay {
                    item.members.retain(|key| !moving.members.contains(key));
                }
            });
        }
        let at = next.all.iter().position(|page| page.id == to).ok_or(Refused::Same)?;
        let mut id = moving.id;
        let page = &mut next.all[at];
        match place {
            Place::Join(onto) | Place::JoinPlot(onto) => {
                page.item_mut(onto).ok_or(Refused::Same)?.members.extend(moving.members);
                id = onto;
            }
            Place::JoinAxis { item: onto, onto: axis, side } => {
                if from != Some(onto) {
                    page.item_mut(onto)
                        .ok_or(Refused::Same)?
                        .members
                        .extend(moving.members.clone());
                }
                if let Some(item) = page.item_mut(onto) {
                    item.put_on_axis_at(&moving.members, axis, side);
                }
                id = onto;
            }
            Place::Anywhere => *page = page.put_anywhere(&moving, room)?,
            Place::Beside(of, side) => {
                let mut new = Some(moving);
                page.root = page.root.take().map(|root| root.beside(of, side, &mut new));
                if new.is_some() {
                    return Err(Refused::Same);
                }
                page.fits(room)?;
            }
            Place::Edge(side) => {
                page.root = Some(match page.root.take() {
                    None => Cell::Plot(moving),
                    Some(root) => {
                        // As much as each of the others has, if it is beside several.
                        let n = match &root {
                            Cell::Split(split) if split.down == side.is_down() => split.parts.len(),
                            _ => 1,
                        };
                        pair(root, side, moving, 1.0 / (n + 1) as f32)
                    }
                });
                if next.all[at].root == self.all[at].root {
                    return Err(Refused::Same);
                }
                next.all[at].fits(room)?;
            }
        }
        for page in &mut next.all {
            page.change(|item| item.tidy());
        }
        Ok((next, id))
    }

    /// Split a group into single plots.
    pub fn ungroup(&mut self, id: ItemId, room: Vec2) -> Result<(), Refused> {
        let Some(item) = self.item(id).cloned() else { return Ok(()) };
        for &key in item.members.iter().skip(1) {
            self.detach(id, key, room)?;
        }
        Ok(())
    }

    /// Have a plot be the one at that place of its page, counted as that is read.
    pub fn reorder(&mut self, id: ItemId, to: usize) {
        let page = self.all.iter_mut().find(|page| page.item(id).is_some());
        if let Some(page) = page {
            page.reorder(id, to);
        }
    }

    pub fn arrange(&mut self, id: ItemId, arrangement: Arrangement) {
        if let Some(item) = self.item_mut(id) {
            item.set_arrangement(arrangement);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsmodel::SeriesId;

    const ROOM: Vec2 = Vec2::new(1200.0, 900.0);

    fn key(n: u32) -> SeriesKey {
        SeriesKey { file: 1, series: SeriesId(n) }
    }

    /// A tree in words: `[a|b]` beside one another, `[a/b]` one below the other, and the plots of
    /// a group with a `+`.
    fn shape(page: &Page) -> String {
        fn of(cell: &Cell) -> String {
            match cell {
                Cell::Plot(item) => {
                    let names = item.members.iter().map(|key| key.series.0.to_string());
                    names.collect::<Vec<_>>().join("+")
                }
                Cell::Split(split) => {
                    let parts: Vec<String> = split.parts.iter().map(|(_, cell)| of(cell)).collect();
                    format!("[{}]", parts.join(if split.down { "/" } else { "|" }))
                }
            }
        }
        page.root.as_ref().map(of).unwrap_or_default()
    }

    fn at(pages: &Pages, n: u32) -> ItemId {
        pages.active().item_of(key(n)).expect("a plot")
    }

    fn with(n: u32) -> Pages {
        let mut pages = Pages::default();
        for i in 0..n {
            pages.add(key(i), ROOM);
        }
        pages
    }

    #[test]
    fn new_plots_go_where_the_most_room_is() {
        let mut pages = with(2);
        assert_eq!(shape(pages.active()), "[0/1]", "wide, but not as wide as two need");
        pages.add(key(2), ROOM);
        pages.add(key(3), ROOM);
        assert_eq!(shape(pages.active()), "[[0|2]/[1|3]]");
        let id = pages.add(key(2), ROOM);
        assert_eq!((id, pages.active().items().len()), (at(&pages, 2), 4), "it is there");
        assert!(is_here(id));
    }

    #[test]
    fn a_page_that_is_full_is_followed_by_another() {
        let pages = with(MOST as u32 + 3);
        assert_eq!(pages.all.len(), 2);
        assert_eq!(pages.all.iter().map(|page| page.items().len()).sum::<usize>(), MOST + 3);
        assert_eq!(pages.active().name, "Analysis 2");
        // Where there is hardly room for one there is one on each.
        let mut pages = Pages::default();
        for i in 0..3 {
            pages.add(key(i), Vec2::new(300.0, 200.0));
        }
        assert_eq!(pages.all.len(), 3);
    }

    #[test]
    fn a_plot_goes_beside_another_on_it_or_beside_all() {
        let mut pages = with(2);
        let page = pages.active().id;
        let (a, b) = (at(&pages, 0), at(&pages, 1));
        let mut put = |n: u32, place: Place| {
            pages.drop(Dragged::Series(key(n)), page, place, ROOM).unwrap();
            shape(pages.active())
        };
        assert_eq!(put(2, Place::Beside(a, Side::Left)), "[[2|0]/1]");
        // The same way as those it is among: one more of them, with half of the room of one.
        assert_eq!(put(3, Place::Beside(a, Side::Right)), "[[2|0|3]/1]");
        assert_eq!(put(4, Place::Join(b)), "[[2|0|3]/1+4]");
        assert_eq!(put(5, Place::Edge(Side::Right)), "[[[2|0|3]/1+4]|5]");
        // What is on the page already moves.
        assert_eq!(put(3, Place::Edge(Side::Bottom)), "[[[[2|0]/1+4]|5]/3]");
        assert_eq!(put(5, Place::Beside(a, Side::Right)), "[[2|0|5]/1+4/3]");
        assert_eq!(put(4, Place::Beside(b, Side::Top)), "[[2|0|5]/4/1/3]");
        let shares: f32 = match &pages.active().root {
            Some(Cell::Split(split)) => split.parts.iter().map(|(share, _)| share).sum(),
            _ => 0.0,
        };
        assert!((shares - 1.0).abs() < 1e-5);
    }

    #[test]
    fn what_would_change_nothing_or_has_no_room_is_refused() {
        let mut pages = with(2);
        let page = pages.active().id;
        let (a, b) = (at(&pages, 0), at(&pages, 1));
        let before = pages.all.clone();
        let mut refused = |what: Dragged, place: Place, room: Vec2| {
            let why = pages.drop(what, page, place, room).unwrap_err();
            assert_eq!(pages.all, before);
            why
        };
        assert_eq!(refused(Dragged::Item(a), Place::Join(a), ROOM), Refused::Same);
        assert_eq!(refused(Dragged::Item(a), Place::Beside(a, Side::Top), ROOM), Refused::Same);
        assert_eq!(refused(Dragged::Series(key(0)), Place::Join(a), ROOM), Refused::Same);
        assert_eq!(refused(Dragged::Item(a), Place::Edge(Side::Top), ROOM), Refused::Same);
        let small = Vec2::new(2.0 * LEAST.x, 900.0);
        let new = Dragged::Series(key(9));
        assert_eq!(refused(new, Place::Beside(b, Side::Left), small), Refused::TooSmall);
        // Four splits in one another, but no fifth.
        let huge = Vec2::splat(1e5);
        let mut last = b;
        for (i, side) in [Side::Right, Side::Bottom, Side::Right].into_iter().enumerate() {
            let new = Dragged::Series(key(10 + i as u32));
            last = pages.drop(new, page, Place::Beside(last, side), huge).unwrap();
        }
        let new = Dragged::Series(key(20));
        let why = pages.drop(new, page, Place::Beside(last, Side::Bottom), huge).unwrap_err();
        assert_eq!(why, Refused::TooDeep);
        assert!(pages.drop(new, page, Place::Beside(last, Side::Right), huge).is_ok());
    }

    #[test]
    fn a_series_is_once_on_a_page_and_can_be_on_several() {
        let mut pages = with(2);
        let first = pages.active().id;
        let a = at(&pages, 0);
        let second = pages.add_page();
        pages.add(key(0), ROOM);
        assert!(pages.page(first).unwrap().contains(key(0)) && pages.active().contains(key(0)));
        assert_eq!(pages.plotted().len(), 2);
        let refused = pages.drop(Dragged::Item(a), second, Place::Anywhere, ROOM);
        assert_eq!(refused, Err(Refused::There));
        // Another moves there, and is gone from where it was.
        let b = pages.page(first).unwrap().item_of(key(1)).unwrap();
        assert_eq!(pages.drop(Dragged::Item(b), second, Place::Anywhere, ROOM), Ok(b));
        assert_eq!(shape(pages.page(first).unwrap()), "0");
        assert_eq!(shape(pages.page(second).unwrap()), "[0/1]");
        // Taken off, it is off the page that is open.
        pages.remove(key(0));
        assert!(pages.page(first).unwrap().contains(key(0)) && !pages.active().contains(key(0)));
        pages.remove_file(1);
        assert!(pages.all.iter().all(|page| page.root.is_none()));
    }

    #[test]
    fn pages_are_added_moved_named_and_taken_away() {
        let mut pages = Pages::default();
        let first = pages.active().id;
        let (second, third) = (pages.add_page(), pages.add_page());
        let names = |pages: &Pages| -> Vec<String> {
            pages.all.iter().map(|page| page.name.clone()).collect()
        };
        assert_eq!(names(&pages), ["Analysis 1", "Analysis 2", "Analysis 3"]);
        pages.move_page(third, 0);
        pages.rename(second, "  Engine ");
        pages.rename(first, " ");
        assert_eq!(names(&pages), ["Analysis 3", "Analysis 1", "Engine"]);
        pages.remove_page(third);
        assert_eq!(pages.active().id, first, "the one that is where it was");
        assert_eq!(pages.all.len(), 2);
        pages.remove_page(first);
        pages.remove_page(second);
        assert_eq!(names(&pages), ["Analysis 1"], "there is always one");
    }

    #[test]
    fn a_group_comes_apart_again() {
        let mut pages = with(1);
        let (page, a) = (pages.active().id, at(&pages, 0));
        for n in 1..4 {
            pages.drop(Dragged::Series(key(n)), page, Place::Join(a), ROOM).unwrap();
        }
        assert_eq!(shape(pages.active()), "0+1+2+3");
        let one = pages.detach(a, key(1), ROOM).unwrap();
        assert_eq!((shape(pages.active()).as_str(), at(&pages, 1)), ("[0+2+3/1]", one));
        pages.ungroup(a, ROOM).unwrap();
        assert_eq!(pages.active().items().len(), 4);
        assert_eq!(at(&pages, 0), a, "the first keeps its number, and so its figure");
    }

    #[test]
    fn a_divider_gives_one_what_it_takes_from_the_other() {
        let mut pages = with(4);
        let room = Rect::from_min_size(Pos2::new(10.0, 20.0), ROOM);
        let (plots, dividers) = pages.active().lay(room);
        assert_eq!((plots.len(), dividers.len()), (4, 3));
        let whole = plots.iter().map(|(_, rect)| *rect).reduce(|a, b| a.union(b)).unwrap();
        assert!((whole.min - room.min).length() + (whole.max - room.max).length() < 0.1);
        let beside = dividers.iter().find(|d| !d.down).unwrap().clone();
        let width = |pages: &Pages| pages.active().lay(room).0[0].1.width();
        let before = width(&pages);
        pages.active_mut().move_divider(&beside, 100.0, room);
        assert!((width(&pages) - before - 100.0).abs() < 0.1);
        // No further than there is enough for the other, and back.
        pages.active_mut().move_divider(&beside, 1e6, room);
        assert!((ROOM.x - GAP - width(&pages) - LEAST.x).abs() < 0.1);
        pages.active_mut().move_divider(&beside, -1e6, room);
        assert!((width(&pages) - LEAST.x).abs() < 0.1);
        pages.active_mut().equalize();
        assert!((width(&pages) - before).abs() < 0.1);
    }

    #[test]
    fn each_has_enough_as_long_as_there_is_enough_for_all() {
        let mut pages = with(1);
        let (page, a) = (pages.active().id, at(&pages, 0));
        // Always below the first, which would have half of what it had every time.
        for n in 1..5 {
            let place = Place::Beside(a, Side::Bottom);
            pages.drop(Dragged::Series(key(n)), page, place, ROOM).unwrap();
        }
        let (plots, _) = pages.active().lay(Rect::from_min_size(Pos2::ZERO, ROOM));
        assert!(plots.iter().all(|(_, rect)| rect.height() >= LEAST.y - 0.1), "{plots:?}");
        let place = Place::Beside(a, Side::Bottom);
        let why = pages.drop(Dragged::Series(key(9)), page, place, ROOM);
        assert_eq!(why, Err(Refused::TooSmall), "six of them need more than there is");
    }

    #[test]
    fn a_plot_goes_to_a_place_and_the_places_stay() {
        // Two beside one another over a third, and right of all that one from top to bottom.
        let mut pages = with(1);
        let (page, a) = (pages.active().id, at(&pages, 0));
        let put = |pages: &mut Pages, n: u32, place: Place| {
            pages.drop(Dragged::Series(key(n)), page, place, ROOM).unwrap()
        };
        put(&mut pages, 1, Place::Beside(a, Side::Bottom));
        put(&mut pages, 2, Place::Beside(a, Side::Right));
        put(&mut pages, 3, Place::Edge(Side::Right));
        assert_eq!(shape(pages.active()), "[[[0|2]/1]|3]");
        let read = |pages: &Pages| -> Vec<u32> {
            let all = pages.active().read();
            all.iter().map(|item| item.members[0].series.0).collect()
        };
        assert_eq!(read(&pages), [0, 2, 3, 1], "a row, and what is below it");
        pages.reorder(at(&pages, 1), 1);
        assert_eq!(
            (read(&pages), shape(pages.active())),
            (vec![0, 1, 2, 3], "[[[0|1]/3]|2]".into())
        );
        pages.reorder(at(&pages, 0), 99);
        assert_eq!(read(&pages), [1, 2, 3, 0]);
        let before = pages.active().clone();
        pages.reorder(at(&pages, 1), 0);
        assert_eq!(*pages.active(), before);
    }

    #[test]
    fn whatever_is_moved_where_nothing_is_lost_or_doubled() {
        // Numbers that look like chance and are the same every time.
        let mut seed = 7u64;
        let mut any = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as usize) % n
        };
        let mut pages = with(9);
        let mut all: Vec<u32> = (0..9).collect();
        for turn in 0..4000 {
            let ids: Vec<ItemId> = pages.active().items().iter().map(|item| item.id).collect();
            let id = ids[any(ids.len())];
            let members = pages.item(id).unwrap().members.clone();
            let what = match any(3) {
                0 => Dragged::Item(id),
                1 => Dragged::Member(id, members[any(members.len())]),
                _ => Dragged::Series(key(any(9) as u32)),
            };
            let place = match any(4) {
                0 => Place::Join(ids[any(ids.len())]),
                1 => Place::Edge(Side::ALL[any(4)]),
                2 => Place::Anywhere,
                _ => Place::Beside(ids[any(ids.len())], Side::ALL[any(4)]),
            };
            let before = pages.all.clone();
            let page = pages.active().id;
            match pages.drop(what, page, place, ROOM) {
                Err(_) => assert_eq!(pages.all, before),
                Ok(id) => {
                    assert!(pages.item(id).is_some(), "{turn}: {what:?} {place:?}");
                    assert_eq!(pages.active().fits(ROOM), Ok(()), "{turn}");
                }
            }
            let mut now: Vec<u32> = pages.active().plotted().iter().map(|k| k.series.0).collect();
            now.sort_unstable();
            all.sort_unstable();
            assert_eq!(now, all, "{turn}: {what:?} {place:?}");
            simple(pages.active().root.as_ref().unwrap(), None);
        }
    }

    #[test]
    fn a_drop_on_the_plot_area_joins_and_one_on_an_axis_puts_the_curves_there() {
        let mut pages = with(3);
        let page = pages.active().id;
        let a = at(&pages, 0);
        pages.drop(Dragged::Series(key(1)), page, Place::JoinPlot(a), ROOM).unwrap();
        assert_eq!(pages.item(a).unwrap().members, [key(0), key(1)]);
        pages.arrange(a, Arrangement::TogetherOwnY);
        pages
            .drop(
                Dragged::Series(key(2)),
                page,
                Place::JoinAxis {
                    item: a,
                    onto: Some(key(0)),
                    side: crate::layout::AxisSide::Middle,
                },
                ROOM,
            )
            .unwrap();
        assert_eq!(pages.item(a).unwrap().axes, [vec![key(0), key(2)]]);
        pages.arrange(a, Arrangement::Stacked);
        pages
            .drop(
                Dragged::Member(a, key(1)),
                page,
                Place::JoinAxis {
                    item: a,
                    onto: Some(key(0)),
                    side: crate::layout::AxisSide::Middle,
                },
                ROOM,
            )
            .unwrap();
        assert_eq!(pages.item(a).unwrap().bands_of(), [vec![key(0), key(1)], vec![key(2)]]);
        pages.arrange(a, Arrangement::Together);
        pages
            .drop(
                Dragged::Member(a, key(2)),
                page,
                Place::JoinAxis {
                    item: a,
                    onto: Some(key(0)),
                    side: crate::layout::AxisSide::Left,
                },
                ROOM,
            )
            .unwrap();
        assert_eq!(pages.item(a).unwrap().arrangement, Arrangement::TogetherOwnY);
        pages
            .drop(
                Dragged::Member(a, key(2)),
                page,
                Place::JoinAxis {
                    item: a,
                    onto: Some(key(0)),
                    side: crate::layout::AxisSide::Middle,
                },
                ROOM,
            )
            .unwrap();
        assert_eq!(pages.item(a).unwrap().arrangement, Arrangement::Together);

        pages.arrange(a, Arrangement::TogetherOwnY);
        pages
            .drop(
                Dragged::Member(a, key(2)),
                page,
                Place::JoinAxis {
                    item: a,
                    onto: Some(key(0)),
                    side: crate::layout::AxisSide::Middle,
                },
                ROOM,
            )
            .unwrap();
        assert!(!pages.item(a).unwrap().axes.is_empty());
        pages.arrange(a, Arrangement::Together);
        assert_eq!(pages.item(a).unwrap().arrangement, Arrangement::Together);
        assert!(pages.item(a).unwrap().axes.is_empty());

        pages.arrange(a, Arrangement::TogetherOwnY);
        pages
            .drop(
                Dragged::Axis(a, key(2)),
                page,
                Place::JoinAxis {
                    item: a,
                    onto: Some(key(0)),
                    side: crate::layout::AxisSide::Middle,
                },
                ROOM,
            )
            .unwrap();
        assert_eq!(pages.item(a).unwrap().axes, [vec![key(0), key(2)]]);
    }

    fn simple(cell: &Cell, over: Option<bool>) {
        if let Cell::Split(split) = cell {
            assert!(split.parts.len() > 1 && over != Some(split.down));
            assert!((split.parts.iter().map(|(share, _)| share).sum::<f32>() - 1.0).abs() < 1e-3);
            split.parts.iter().for_each(|(_, cell)| simple(cell, Some(split.down)));
        }
    }
}
