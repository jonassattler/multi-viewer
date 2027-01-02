//! What the plot pane holds, apart from how it is drawn: a vertical stack of items, each a
//! plot of one series or a group of plots, and the moves a drag can make on it.

use serde::{Deserialize, Serialize};

use crate::files::{FileId, SeriesKey};
use crate::tr;

pub type ItemId = u64;

/// The items of the Analysis tab are numbered from here up, page by page; what is below is of the
/// plots over time.
pub(crate) const ANALYSIS_ITEMS: ItemId = 1 << 40;

/// How a group draws its plots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupMode {
    /// Every plot in a band of its own, one below the other.
    #[default]
    Separate,
    /// One window, one y axis for all.
    Same,
    /// One window, a y axis for each.
    Shared,
}

impl GroupMode {
    pub const ALL: [GroupMode; 3] = [GroupMode::Separate, GroupMode::Same, GroupMode::Shared];

    pub fn label(self) -> &'static str {
        match self {
            GroupMode::Separate => tr!("plots-mode-separate"),
            GroupMode::Same => tr!("plots-mode-same"),
            GroupMode::Shared => tr!("plots-mode-shared"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            GroupMode::Separate => tr!("plots-mode-separate.hint"),
            GroupMode::Same => tr!("plots-mode-same.hint"),
            GroupMode::Shared => tr!("plots-mode-shared.hint"),
        }
    }

    /// The one that an arrangement is like, if there is one: [`Arrangement::like`] the other way.
    pub fn like(of: Arrangement) -> Option<GroupMode> {
        GroupMode::ALL.into_iter().find(|&mode| Arrangement::like(mode) == of)
    }
}

/// How the plots of a group in the Analysis tab are to one another, and which of their axes they
/// have in common. An axis that is not common is each plot's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Arrangement {
    /// One below the other, with a y each: along x they are moved and zoomed together,
    #[default]
    Stacked,
    /// or each by itself.
    StackedOwnX,
    /// Side by side, with the same y: along x each is moved and zoomed by itself,
    Beside,
    /// or all together.
    BesideCommonX,
    /// In one window, on the same axes,
    Together,
    /// or with one of them each, or both.
    TogetherOwnY,
    TogetherOwnX,
    TogetherOwnXY,
}

impl Arrangement {
    pub const ALL: [Arrangement; 8] = [
        Arrangement::Stacked,
        Arrangement::StackedOwnX,
        Arrangement::Beside,
        Arrangement::BesideCommonX,
        Arrangement::Together,
        Arrangement::TogetherOwnY,
        Arrangement::TogetherOwnX,
        Arrangement::TogetherOwnXY,
    ];

    /// The one that is like that of plots over time.
    pub fn like(mode: GroupMode) -> Arrangement {
        match mode {
            GroupMode::Separate => Arrangement::Stacked,
            GroupMode::Same => Arrangement::Together,
            GroupMode::Shared => Arrangement::TogetherOwnY,
        }
    }

    /// Whether all lines are in one window.
    pub fn in_one(self) -> bool {
        use Arrangement::{Together, TogetherOwnX, TogetherOwnXY, TogetherOwnY};
        matches!(self, Together | TogetherOwnY | TogetherOwnX | TogetherOwnXY)
    }

    pub fn side_by_side(self) -> bool {
        matches!(self, Arrangement::Beside | Arrangement::BesideCommonX)
    }

    pub fn common_x(self) -> bool {
        use Arrangement::{BesideCommonX, Stacked, Together, TogetherOwnY};
        matches!(self, Stacked | BesideCommonX | Together | TogetherOwnY)
    }

    pub fn common_y(self) -> bool {
        self.side_by_side() || matches!(self, Arrangement::Together | Arrangement::TogetherOwnX)
    }

    /// The nearest to it for plots that are over nothing in common: with an x each.
    #[must_use]
    pub fn apart(self) -> Arrangement {
        match self {
            Arrangement::BesideCommonX => Arrangement::Beside,
            _ if self.common_x() => Arrangement::StackedOwnX,
            _ => self,
        }
    }

    /// The nearest to it for plots that cannot be on top of one another: with a window each.
    #[must_use]
    pub fn in_bands(self) -> Arrangement {
        match self.in_one() {
            true if self.common_x() => Arrangement::Stacked,
            true => Arrangement::StackedOwnX,
            false => self,
        }
    }

    /// The same windows, with a y axis each.
    #[must_use]
    pub fn with_own_y(self) -> Arrangement {
        match self {
            Arrangement::Together => Arrangement::TogetherOwnY,
            Arrangement::TogetherOwnX => Arrangement::TogetherOwnXY,
            other => other,
        }
    }

    /// The same windows, with one y axis for all.
    #[must_use]
    pub fn with_common_y(self) -> Arrangement {
        match self {
            Arrangement::TogetherOwnY => Arrangement::Together,
            Arrangement::TogetherOwnXY => Arrangement::TogetherOwnX,
            other => other,
        }
    }
}

/// Where on a y axis something is dropped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AxisSide {
    /// The inner three fifths: onto this axis.
    #[default]
    Middle,
    /// The left fifth: a new axis left of this one.
    Left,
    /// The right fifth: a new axis right of this one.
    Right,
}

/// How plots are drawn once they are put together, until something else is picked for the group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grouped {
    /// Those over time.
    pub over_time: GroupMode,
    /// Those in the Analysis tab.
    pub analysis: Arrangement,
}

impl Default for Grouped {
    /// In one window over time, where they are seen beside one another whatever they measure.
    fn default() -> Grouped {
        Grouped { over_time: GroupMode::Shared, analysis: Arrangement::Stacked }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: ItemId,
    pub members: Vec<SeriesKey>,
    /// How a group over time is drawn, and how one in the Analysis tab.
    pub mode: GroupMode,
    pub arrangement: Arrangement,
    /// Whether an axis, x or y, is logarithmic, where that was said and not left to the script.
    pub log: [Option<bool>; 2],
    /// Only its header is shown.
    pub collapsed: bool,
    /// Curves that share an own y axis, when the group has an axis each. Empty: each its own.
    pub axes: Vec<Vec<SeriesKey>>,
    /// Curves that share a band, when the group is drawn apart. Empty: each its own band.
    pub bands: Vec<Vec<SeriesKey>>,
    /// One series of each y axis, left to right. Empty: the order of the lines.
    pub axis_order: Vec<SeriesKey>,
    /// Bands, by a series in them, that draw a y axis each.
    pub own_bands: Vec<SeriesKey>,
}

impl Item {
    pub fn new(id: ItemId, members: Vec<SeriesKey>) -> Item {
        let (mode, arrangement) = (GroupMode::default(), Arrangement::default());
        Item {
            id,
            members,
            mode,
            arrangement,
            log: [None; 2],
            collapsed: false,
            axes: Vec::new(),
            bands: Vec::new(),
            axis_order: Vec::new(),
            own_bands: Vec::new(),
        }
    }

    pub fn is_group(&self) -> bool {
        self.members.len() > 1
    }

    /// Draw this group over time as `mode`. A common y axis keeps no axis groups.
    pub fn set_mode(&mut self, mode: GroupMode) {
        self.mode = mode;
        if mode == GroupMode::Same {
            self.forget_axes();
        }
    }

    /// Draw this group in the Analysis tab as `arrangement`. One window with a common y
    /// keeps no axis groups.
    pub fn set_arrangement(&mut self, arrangement: Arrangement) {
        self.arrangement = arrangement;
        if arrangement.in_one() && arrangement.common_y() {
            self.forget_axes();
        }
    }

    fn forget_axes(&mut self) {
        self.axes.clear();
        self.axis_order.clear();
    }

    /// How this item shares its y axes: the mode over time, the arrangement in the Analysis tab.
    pub fn grouping(&self) -> GroupMode {
        if self.id >= ANALYSIS_ITEMS {
            if !self.arrangement.in_one() {
                GroupMode::Separate
            } else if self.arrangement.common_y() {
                GroupMode::Same
            } else {
                GroupMode::Shared
            }
        } else {
            self.mode
        }
    }

    /// The bands this item is drawn as, when it is drawn apart.
    pub fn bands_of(&self) -> Vec<Vec<SeriesKey>> {
        if self.grouping() != GroupMode::Separate || !self.is_group() {
            return vec![self.members.clone()];
        }
        let mut bands = if self.bands.is_empty() {
            self.members.iter().map(|&k| vec![k]).collect::<Vec<_>>()
        } else {
            self.bands.clone()
        };
        for &key in &self.members {
            if !bands.iter().any(|b| b.contains(&key)) {
                bands.push(vec![key]);
            }
        }
        bands.retain(|b| !b.is_empty());
        bands
    }

    /// Whether this band draws a y axis each.
    pub fn band_own_axes(&self, members: &[SeriesKey]) -> bool {
        self.own_bands.iter().any(|k| members.contains(k))
    }

    /// The series that share the y axis of `key`.
    pub fn keys_on_axis(&self, key: SeriesKey) -> Vec<SeriesKey> {
        if !self.members.contains(&key) {
            return Vec::new();
        }
        let pool = if self.grouping() == GroupMode::Separate {
            self.bands_of().into_iter().find(|b| b.contains(&key)).unwrap_or_else(|| vec![key])
        } else {
            self.members.clone()
        };
        if self.grouping() == GroupMode::Same
            || (self.grouping() == GroupMode::Separate && !self.band_own_axes(&pool))
        {
            return pool;
        }
        if let Some(group) = self.axes.iter().find(|g| g.contains(&key)) {
            return group.iter().copied().filter(|k| pool.contains(k)).collect();
        }
        vec![key]
    }

    /// The series that stand for the axis of `key`.
    fn axis_rep(&self, key: SeriesKey) -> SeriesKey {
        self.axes.iter().find(|g| g.contains(&key)).and_then(|g| g.first().copied()).unwrap_or(key)
    }

    /// Put these curves on the axis of `onto`, or leave them as the mode has them.
    pub fn put_on_axis(&mut self, keys: &[SeriesKey], onto: Option<SeriesKey>) {
        self.put_on_axis_at(keys, onto, AxisSide::Middle);
    }

    /// Put these curves on the axis of `onto`, or on a new axis beside it.
    pub fn put_on_axis_at(&mut self, keys: &[SeriesKey], onto: Option<SeriesKey>, side: AxisSide) {
        let Some(onto) = onto else { return };
        if self.grouping() == GroupMode::Separate {
            self.put_in_band(keys, onto);
        }
        match side {
            AxisSide::Middle => self.join_axis(keys, onto),
            AxisSide::Left | AxisSide::Right => self.split_axis(keys, onto, side == AxisSide::Left),
        }
        self.tidy();
    }

    fn put_in_band(&mut self, keys: &[SeriesKey], onto: SeriesKey) {
        if self.bands.is_empty() {
            self.bands = self.members.iter().map(|&k| vec![k]).collect();
        }
        for band in &mut self.bands {
            band.retain(|k| !keys.contains(k) || *k == onto);
        }
        if let Some(band) = self.bands.iter_mut().find(|b| b.contains(&onto)) {
            for &key in keys {
                if !band.contains(&key) {
                    band.push(key);
                }
            }
        }
    }

    fn join_axis(&mut self, keys: &[SeriesKey], onto: SeriesKey) {
        let own = self.grouping() == GroupMode::Shared
            || (self.grouping() == GroupMode::Separate
                && self
                    .bands_of()
                    .into_iter()
                    .find(|b| b.contains(&onto))
                    .is_some_and(|b| self.band_own_axes(&b)));
        if !own {
            return;
        }
        for group in &mut self.axes {
            group.retain(|k| !keys.contains(k));
        }
        let at = self.axes.iter().position(|g| g.contains(&onto));
        match at {
            Some(i) => {
                for &key in keys {
                    if !self.axes[i].contains(&key) {
                        self.axes[i].push(key);
                    }
                }
            }
            None => {
                let mut group = vec![onto];
                for &key in keys {
                    if key != onto {
                        group.push(key);
                    }
                }
                self.axes.push(group);
            }
        }
    }

    fn split_axis(&mut self, keys: &[SeriesKey], onto: SeriesKey, left: bool) {
        let moving: Vec<SeriesKey> =
            keys.iter().copied().filter(|k| self.members.contains(k)).collect();
        if moving.is_empty() {
            return;
        }
        let figure: Vec<SeriesKey> = if self.grouping() == GroupMode::Separate {
            self.bands_of().into_iter().find(|b| b.contains(&onto)).unwrap_or_else(|| vec![onto])
        } else {
            self.members.clone()
        };
        let stay: Vec<SeriesKey> = figure.iter().copied().filter(|k| !moving.contains(k)).collect();
        if stay.is_empty() {
            return;
        }
        if self.grouping() == GroupMode::Same {
            self.set_own_y();
            if stay.len() > 1 {
                self.axes.push(stay.clone());
            }
        } else if self.grouping() == GroupMode::Separate {
            if let Some(&first) = figure.first() {
                if !self.own_bands.contains(&first) {
                    self.own_bands.push(first);
                }
            }
            if stay.len() > 1 && !self.axes.iter().any(|g| stay.iter().all(|k| g.contains(k))) {
                self.axes.push(stay.clone());
            }
        }
        for group in &mut self.axes {
            group.retain(|k| !moving.contains(k));
        }
        if moving.len() > 1 {
            self.axes.push(moving.clone());
        }
        self.place_axis(moving[0], onto, left);
    }

    fn place_axis(&mut self, new: SeriesKey, onto: SeriesKey, left: bool) {
        let mut order = self.axis_reps();
        let onto = self.axis_rep(onto);
        let new = self.axis_rep(new);
        order.retain(|k| *k != new);
        let at = order.iter().position(|k| *k == onto).unwrap_or(order.len());
        let at = if left { at } else { (at + 1).min(order.len()) };
        order.insert(at, new);
        self.axis_order = order;
    }

    fn axis_reps(&self) -> Vec<SeriesKey> {
        let mut reps = Vec::new();
        let members = self.members.clone();
        for &key in &self.axis_order {
            let rep = self.axis_rep(key);
            if members.contains(&rep) && !reps.contains(&rep) {
                reps.push(rep);
            }
        }
        for &key in &members {
            let rep = self.axis_rep(key);
            if !reps.contains(&rep) {
                reps.push(rep);
            }
        }
        reps
    }

    fn set_own_y(&mut self) {
        if self.id >= ANALYSIS_ITEMS {
            self.arrangement = self.arrangement.with_own_y();
        } else {
            self.mode = GroupMode::Shared;
        }
    }

    fn set_common_y(&mut self) {
        if self.id >= ANALYSIS_ITEMS {
            self.arrangement = self.arrangement.with_common_y();
        } else {
            self.mode = GroupMode::Same;
        }
    }

    fn one_axis(&self, members: &[SeriesKey]) -> bool {
        if members.len() <= 1 {
            return true;
        }
        self.axes.iter().any(|g| members.iter().all(|k| g.contains(k)))
    }

    pub(crate) fn tidy(&mut self) {
        let members = self.members.clone();
        for group in &mut self.axes {
            group.retain(|k| members.contains(k));
        }
        self.axes.retain(|g| g.len() > 1);
        for band in &mut self.bands {
            band.retain(|k| members.contains(k));
        }
        self.bands.retain(|b| !b.is_empty());
        if self.grouping() == GroupMode::Separate && self.is_group() {
            for &key in &members {
                if !self.bands.iter().any(|b| b.contains(&key)) {
                    self.bands.push(vec![key]);
                }
            }
        }
        self.axis_order.retain(|k| members.contains(k));
        if self.grouping() == GroupMode::Separate {
            let bands = self.bands_of();
            let keep: Vec<SeriesKey> = self
                .own_bands
                .iter()
                .copied()
                .filter(|mark| bands.iter().any(|b| b.contains(mark) && !self.one_axis(b)))
                .collect();
            self.own_bands = keep;
        } else if self.grouping() == GroupMode::Shared && self.one_axis(&members) {
            self.set_common_y();
            self.forget_axes();
        } else if self.grouping() == GroupMode::Same {
            self.forget_axes();
        }
    }
}

/// What is being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dragged {
    /// A whole plot or group, by its handle.
    Item(ItemId),
    /// One plot of a group, by its chip.
    Member(ItemId, SeriesKey),
    /// A series from the tree.
    Series(SeriesKey),
    /// A y axis of a group, by one series on it.
    Axis(ItemId, SeriesKey),
}

/// Where it is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Between items: before the item at this index, or at the end.
    Insert(usize),
    /// Onto an item, to join it.
    Join(ItemId),
    /// Onto the plot area of an item: the same as joining it.
    JoinPlot(ItemId),
    /// Onto a y axis of an item: join it, and put the curves on that axis.
    /// `onto` is a series already on that axis; none is the common axis.
    JoinAxis { item: ItemId, onto: Option<SeriesKey>, side: AxisSide },
}

#[derive(Clone, Debug, Default)]
pub struct Pane {
    pub items: Vec<Item>,
    next: ItemId,
}

impl Pane {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn contains(&self, key: SeriesKey) -> bool {
        self.item_of(key).is_some()
    }

    pub fn item_of(&self, key: SeriesKey) -> Option<ItemId> {
        self.items.iter().find(|i| i.members.contains(&key)).map(|i| i.id)
    }

    pub fn index_of(&self, id: ItemId) -> Option<usize> {
        self.items.iter().position(|i| i.id == id)
    }

    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_mut(&mut self, id: ItemId) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// Every plotted series, top to bottom.
    pub fn plotted(&self) -> impl Iterator<Item = SeriesKey> + '_ {
        self.items.iter().flat_map(|i| i.members.iter().copied())
    }

    pub fn count(&self) -> usize {
        self.items.iter().map(|i| i.members.len()).sum()
    }

    fn new_item(&mut self, members: Vec<SeriesKey>) -> Item {
        self.next += 1;
        Item::new(self.next, members)
    }

    /// Plot a series at the bottom; the item it is in.
    pub fn add(&mut self, key: SeriesKey) -> ItemId {
        if let Some(id) = self.item_of(key) {
            return id;
        }
        let item = self.new_item(vec![key]);
        let id = item.id;
        self.items.push(item);
        id
    }

    /// Plot a series right below the plot of another, or below the group that is in; at the
    /// bottom while the other is not plotted. The item it is in.
    pub fn add_below(&mut self, key: SeriesKey, other: SeriesKey) -> ItemId {
        let below = self.item_of(other).and_then(|id| self.index_of(id));
        let (Some(at), None) = (below, self.item_of(key)) else { return self.add(key) };
        let item = self.new_item(vec![key]);
        let id = item.id;
        self.items.insert(at + 1, item);
        id
    }

    /// Plot several series as one group at the bottom.
    pub fn add_group(&mut self, keys: &[SeriesKey], mode: GroupMode) -> Option<ItemId> {
        let keys: Vec<SeriesKey> = keys.iter().copied().filter(|&k| !self.contains(k)).collect();
        if keys.is_empty() {
            return None;
        }
        let mut item = self.new_item(keys);
        item.mode = mode;
        let id = item.id;
        self.items.push(item);
        Some(id)
    }

    /// Take a series out of the pane; whether it was there.
    pub fn remove(&mut self, key: SeriesKey) -> bool {
        let before = self.count();
        for item in &mut self.items {
            item.members.retain(|&k| k != key);
        }
        self.items.retain(|i| !i.members.is_empty());
        self.count() != before
    }

    pub fn remove_item(&mut self, id: ItemId) {
        self.items.retain(|i| i.id != id);
    }

    pub fn remove_file(&mut self, file: FileId) {
        for item in &mut self.items {
            item.members.retain(|k| k.file != file);
        }
        self.items.retain(|i| !i.members.is_empty());
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Split a group into single plots where it stands.
    pub fn ungroup(&mut self, id: ItemId) {
        let Some(at) = self.index_of(id) else { return };
        if !self.items[at].is_group() {
            return;
        }
        let group = self.items.remove(at);
        let mut first = true;
        let mut singles = Vec::new();
        for key in group.members {
            // The first plot keeps the group's id, so its figure carries on.
            let item = if first {
                first = false;
                Item { collapsed: group.collapsed, ..Item::new(group.id, vec![key]) }
            } else {
                self.new_item(vec![key])
            };
            singles.push(item);
        }
        self.items.splice(at..at, singles);
    }

    /// Take one plot out of a group and plot it alone right below; whether there was one to
    /// take out.
    pub fn detach(&mut self, id: ItemId, key: SeriesKey) -> bool {
        match self.index_of(id) {
            Some(at) if self.items[at].is_group() => {
                self.put(Dragged::Member(id, key), Target::Insert(at + 1))
            }
            _ => false,
        }
    }

    /// What a group is drawn as that dropping this there makes; None where it makes none. A group
    /// keeps what it is drawn as, dropped onto a plot as well as where a plot is dropped onto it,
    /// and only two single plots are drawn as `usual`.
    fn mode_joined(&self, dragged: Dragged, onto: ItemId, usual: GroupMode) -> Option<GroupMode> {
        let onto = self.item(onto).filter(|item| !item.is_group())?;
        let moved = match dragged {
            Dragged::Item(id) => self.item(id).filter(|item| item.is_group()),
            Dragged::Member(..) | Dragged::Series(_) | Dragged::Axis(..) => None,
        };
        moved.filter(|item| item.id != onto.id).map(|item| item.mode).or(Some(usual))
    }

    /// Apply a drop, with the group it may make of two plots drawn as `usual`; whether anything
    /// changed.
    pub fn drop(&mut self, dragged: Dragged, target: Target, usual: GroupMode) -> bool {
        let join = match target {
            Target::Join(onto) | Target::JoinPlot(onto) | Target::JoinAxis { item: onto, .. } => {
                Some(onto)
            }
            Target::Insert(_) => None,
        };
        let made =
            join.and_then(|onto| self.mode_joined(dragged, onto, usual).map(|mode| (onto, mode)));
        let keys = self.keys_of(dragged);
        let done = self.put(dragged, target);
        if let Some((onto, mode)) = made.filter(|_| done) {
            if let Some(item) = self.item_mut(onto) {
                item.mode = mode;
            }
        }
        if let (true, Target::JoinAxis { item, onto, side }) = (done, target) {
            if let Some(held) = self.item_mut(item) {
                held.put_on_axis_at(&keys, onto, side);
            }
        }
        if done {
            self.tidy();
        }
        done
    }

    fn keys_of(&self, dragged: Dragged) -> Vec<SeriesKey> {
        match dragged {
            Dragged::Item(id) => self.item(id).map(|i| i.members.clone()).unwrap_or_default(),
            Dragged::Member(_, key) | Dragged::Series(key) => vec![key],
            Dragged::Axis(id, key) => {
                self.item(id).map(|i| i.keys_on_axis(key)).unwrap_or_default()
            }
        }
    }

    fn tidy(&mut self) {
        for item in &mut self.items {
            item.tidy();
        }
    }

    fn put(&mut self, dragged: Dragged, target: Target) -> bool {
        // A series already plotted moves as its plot does.
        let dragged = match dragged {
            Dragged::Series(key) => match self.item_of(key) {
                Some(id) => Dragged::Member(id, key),
                None => Dragged::Series(key),
            },
            other => other,
        };
        // A member of a plot of its own is the plot.
        let dragged = match dragged {
            Dragged::Member(id, _) if self.item(id).is_some_and(|i| !i.is_group()) => {
                Dragged::Item(id)
            }
            other => other,
        };
        match (dragged, target) {
            (Dragged::Item(src), Target::Insert(at)) => {
                let Some(from) = self.index_of(src) else { return false };
                let at = at.min(self.items.len());
                if at == from || at == from + 1 {
                    return false;
                }
                let item = self.items.remove(from);
                let at = if from < at { at - 1 } else { at };
                self.items.insert(at, item);
                true
            }
            (_, Target::JoinPlot(dst)) => self.put(dragged, Target::Join(dst)),
            (Dragged::Member(src, key), Target::JoinAxis { item, .. }) if src == item => {
                self.item(item).is_some_and(|i| i.members.contains(&key))
            }
            (Dragged::Axis(src, key), Target::JoinAxis { item, .. }) if src == item => {
                self.item(item).is_some_and(|i| i.members.contains(&key))
            }
            (Dragged::Item(src) | Dragged::Axis(src, _), Target::JoinAxis { item, .. })
                if src == item =>
            {
                false
            }
            (Dragged::Axis(..), _) => false,
            (_, Target::JoinAxis { item, .. }) => self.put(dragged, Target::Join(item)),
            (Dragged::Item(src), Target::Join(dst)) => {
                if src == dst || self.item(dst).is_none() {
                    return false;
                }
                let Some(from) = self.index_of(src) else { return false };
                let item = self.items.remove(from);
                let target = self.item_mut(dst).expect("checked above");
                target.members.extend(item.members);
                true
            }
            (Dragged::Member(src, key), Target::Insert(at)) => {
                let Some(from) = self.index_of(src) else { return false };
                if !self.items[from].members.contains(&key) {
                    return false;
                }
                self.items[from].members.retain(|&k| k != key);
                let item = self.new_item(vec![key]);
                self.items.insert(at.min(self.items.len()), item);
                true
            }
            (Dragged::Member(src, key), Target::Join(dst)) => {
                if src == dst || self.item(dst).is_none() {
                    return false;
                }
                let Some(from) = self.index_of(src) else { return false };
                if !self.items[from].members.contains(&key) {
                    return false;
                }
                self.items[from].members.retain(|&k| k != key);
                self.item_mut(dst).expect("checked above").members.push(key);
                true
            }
            (Dragged::Series(key), Target::Insert(at)) => {
                let item = self.new_item(vec![key]);
                self.items.insert(at.min(self.items.len()), item);
                true
            }
            (Dragged::Series(key), Target::Join(dst)) => match self.item_mut(dst) {
                Some(item) => {
                    item.members.push(key);
                    true
                }
                None => false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsmodel::SeriesId;

    const USUAL: GroupMode = GroupMode::Shared;

    fn key(n: u32) -> SeriesKey {
        SeriesKey { file: 1, series: SeriesId(n) }
    }

    fn shape(p: &Pane) -> Vec<Vec<u32>> {
        p.items.iter().map(|i| i.members.iter().map(|k| k.series.0).collect()).collect()
    }

    fn pane(n: u32) -> Pane {
        let mut p = Pane::default();
        for i in 0..n {
            p.add(key(i));
        }
        p
    }

    #[test]
    fn plots_over_nothing_in_common_have_an_x_each() {
        use Arrangement::{Beside, BesideCommonX, Stacked, StackedOwnX, Together, TogetherOwnXY};
        for of in Arrangement::ALL {
            let apart = of.apart();
            assert!(!apart.common_x(), "{of:?}");
            assert_eq!(apart.apart(), apart);
            assert_eq!(apart == of, !of.common_x());
            assert!(!(of.in_one() && of.side_by_side()));
            let bands = of.in_bands();
            assert!(!bands.in_one() && bands.common_x() == of.common_x(), "{of:?}");
            assert_eq!(bands == of, !of.in_one());
        }
        assert_eq!(Stacked.apart(), StackedOwnX);
        assert_eq!(Together.apart(), StackedOwnX, "not on top of one another unless one says so");
        assert_eq!(BesideCommonX.apart(), Beside);
        assert_eq!(TogetherOwnXY.apart(), TogetherOwnXY);
    }

    #[test]
    fn adding_twice_plots_once() {
        let mut p = pane(2);
        let id = p.item_of(key(1)).unwrap();
        assert_eq!(p.add(key(1)), id);
        assert_eq!(shape(&p), [vec![0], vec![1]]);
    }

    #[test]
    fn a_series_is_plotted_below_another_or_its_group() {
        let mut p = pane(3);
        let id = p.add_below(key(7), key(0));
        assert_eq!(shape(&p), [vec![0], vec![7], vec![1], vec![2]]);
        assert_eq!(p.add_below(key(7), key(2)), id, "it is plotted already, and stays");
        let last = p.item_of(key(2)).unwrap();
        let first = p.item_of(key(0)).unwrap();
        assert!(p.drop(Dragged::Item(last), Target::Join(first), USUAL));
        p.add_below(key(8), key(2));
        assert_eq!(shape(&p), [vec![0, 2], vec![8], vec![7], vec![1]]);
        p.add_below(key(9), key(5));
        assert_eq!(shape(&p).last(), Some(&vec![9]), "below nothing: at the bottom");
    }

    #[test]
    fn items_move_between_others() {
        let mut p = pane(4);
        let id = p.items[0].id;
        assert!(p.drop(Dragged::Item(id), Target::Insert(3), USUAL));
        assert_eq!(shape(&p), [vec![1], vec![2], vec![0], vec![3]]);
        // Dropped next to itself: nothing to do.
        assert!(!p.drop(Dragged::Item(id), Target::Insert(2), USUAL));
        assert!(!p.drop(Dragged::Item(id), Target::Insert(3), USUAL));
        assert!(p.drop(Dragged::Item(id), Target::Insert(0), USUAL));
        assert_eq!(shape(&p), [vec![0], vec![1], vec![2], vec![3]]);
        assert!(p.drop(Dragged::Item(id), Target::Insert(99), USUAL));
        assert_eq!(shape(&p), [vec![1], vec![2], vec![3], vec![0]]);
    }

    #[test]
    fn dropping_onto_a_plot_makes_a_group() {
        let mut p = pane(3);
        let (a, c) = (p.items[0].id, p.items[2].id);
        assert!(p.drop(Dragged::Item(c), Target::Join(a), USUAL));
        assert_eq!(shape(&p), [vec![0, 2], vec![1]]);
        assert!(p.items[0].is_group());
        assert!(!p.drop(Dragged::Item(a), Target::Join(a), USUAL));
        // A group dropped onto a plot brings all its plots.
        let b = p.items[1].id;
        assert!(p.drop(Dragged::Item(a), Target::Join(b), USUAL));
        assert_eq!(shape(&p), [vec![1, 0, 2]]);
    }

    #[test]
    fn two_plots_are_grouped_as_usual_and_a_group_keeps_how_it_is_drawn() {
        for usual in GroupMode::ALL {
            // By a plot, by a series from the tree, and by one out of a group.
            let mut p = pane(5);
            let ids: Vec<_> = p.items.iter().map(|i| i.id).collect();
            let mode = |p: &Pane, id| p.item(id).unwrap().mode;
            assert!(p.drop(Dragged::Item(ids[1]), Target::Join(ids[0]), usual));
            assert_eq!(mode(&p, ids[0]), usual);
            assert!(p.drop(Dragged::Series(key(9)), Target::Join(ids[2]), usual));
            assert_eq!(mode(&p, ids[2]), usual);
            assert!(p.drop(Dragged::Member(ids[0], key(1)), Target::Join(ids[3]), usual));
            assert_eq!(mode(&p, ids[3]), usual);
            // What was picked for a group stays, whatever is put into it,
            let other = GroupMode::ALL.into_iter().find(|&mode| mode != usual).unwrap();
            p.item_mut(ids[3]).unwrap().mode = other;
            assert!(p.drop(Dragged::Item(ids[0]), Target::Join(ids[3]), usual));
            assert_eq!(mode(&p, ids[3]), other);
            assert!(p.drop(Dragged::Item(ids[2]), Target::Join(ids[3]), usual));
            assert_eq!(mode(&p, ids[3]), other);
            // and it goes with the group onto a plot.
            assert!(p.drop(Dragged::Item(ids[3]), Target::Join(ids[4]), usual));
            assert_eq!(mode(&p, ids[4]), other);
            // One that was down to a plot is made anew.
            for n in [0, 1, 2, 3, 9] {
                p.remove(key(n));
            }
            assert!(p.drop(Dragged::Series(key(0)), Target::Join(ids[4]), usual));
            assert_eq!(mode(&p, ids[4]), usual);
        }
    }

    #[test]
    fn a_way_over_time_is_like_one_in_the_analysis_tab() {
        for mode in GroupMode::ALL {
            assert_eq!(GroupMode::like(Arrangement::like(mode)), Some(mode));
        }
        assert_eq!(GroupMode::like(Arrangement::Beside), None);
    }

    #[test]
    fn a_plot_dragged_out_of_a_group_stands_alone() {
        let mut p = pane(3);
        let (a, b) = (p.items[0].id, p.items[1].id);
        p.drop(Dragged::Item(b), Target::Join(a), USUAL);
        assert_eq!(shape(&p), [vec![0, 1], vec![2]]);
        assert!(p.drop(Dragged::Member(a, key(0)), Target::Insert(2), USUAL));
        assert_eq!(shape(&p), [vec![1], vec![2], vec![0]]);
        // The group of one left behind is a plot again, with the group's id.
        assert_eq!(p.items[0].id, a);
        assert!(!p.items[0].is_group());
    }

    #[test]
    fn a_detached_plot_stands_right_below_its_group() {
        let mut p = pane(4);
        let ids: Vec<_> = p.items.iter().map(|i| i.id).collect();
        p.drop(Dragged::Item(ids[1]), Target::Join(ids[0]), USUAL);
        p.drop(Dragged::Item(ids[2]), Target::Join(ids[0]), USUAL);
        assert_eq!(shape(&p), [vec![0, 1, 2], vec![3]]);
        assert!(p.detach(ids[0], key(1)));
        assert_eq!(shape(&p), [vec![0, 2], vec![1], vec![3]]);
        // What is not in it, or is no group, stays as it is.
        assert!(!p.detach(ids[0], key(1)));
        assert!(!p.detach(ids[3], key(3)));
        assert!(p.detach(ids[0], key(0)));
        assert_eq!(shape(&p), [vec![2], vec![0], vec![1], vec![3]]);
    }

    #[test]
    fn a_plot_moves_from_one_group_to_another() {
        let mut p = pane(4);
        let ids: Vec<_> = p.items.iter().map(|i| i.id).collect();
        p.drop(Dragged::Item(ids[1]), Target::Join(ids[0]), USUAL);
        p.drop(Dragged::Item(ids[3]), Target::Join(ids[2]), USUAL);
        assert_eq!(shape(&p), [vec![0, 1], vec![2, 3]]);
        assert!(p.drop(Dragged::Member(ids[0], key(1)), Target::Join(ids[2]), USUAL));
        assert_eq!(shape(&p), [vec![0], vec![2, 3, 1]]);
        assert!(!p.drop(Dragged::Member(ids[2], key(1)), Target::Join(ids[2]), USUAL));
    }

    #[test]
    fn series_from_the_tree() {
        let mut p = pane(2);
        let a = p.items[0].id;
        assert!(p.drop(Dragged::Series(key(7)), Target::Insert(1), USUAL));
        assert_eq!(shape(&p), [vec![0], vec![7], vec![1]]);
        assert!(p.drop(Dragged::Series(key(8)), Target::Join(a), USUAL));
        assert_eq!(shape(&p), [vec![0, 8], vec![7], vec![1]]);
        // One already plotted moves rather than doubling.
        assert!(p.drop(Dragged::Series(key(1)), Target::Join(a), USUAL));
        assert_eq!(shape(&p), [vec![0, 8, 1], vec![7]]);
        assert_eq!(p.count(), 4);
    }

    #[test]
    fn removing_and_ungrouping() {
        let mut p = pane(3);
        let (a, b) = (p.items[0].id, p.items[1].id);
        p.drop(Dragged::Item(b), Target::Join(a), USUAL);
        p.ungroup(a);
        assert_eq!(shape(&p), [vec![0], vec![1], vec![2]]);
        assert_eq!(p.items[0].id, a);
        assert!(p.remove(key(1)));
        assert!(!p.remove(key(1)));
        assert_eq!(shape(&p), [vec![0], vec![2]]);
        p.add(SeriesKey { file: 2, series: SeriesId(0) });
        p.remove_file(1);
        assert_eq!(p.count(), 1);
        p.clear();
        assert!(p.is_empty());
    }

    #[test]
    fn groups_added_at_once() {
        let mut p = pane(1);
        let id = p.add_group(&[key(0), key(1), key(2)], GroupMode::Shared).unwrap();
        assert_eq!(shape(&p), [vec![0], vec![1, 2]]);
        assert_eq!(p.item(id).unwrap().mode, GroupMode::Shared);
        assert_eq!(p.add_group(&[key(1)], GroupMode::Same), None);
    }

    #[test]
    fn a_drop_on_the_plot_area_joins_as_the_diagram_does() {
        let mut p = pane(2);
        let a = p.items[0].id;
        assert!(p.drop(Dragged::Series(key(7)), Target::JoinPlot(a), USUAL));
        assert_eq!(shape(&p), [vec![0, 7], vec![1]]);
        assert!(p.item(a).unwrap().axes.is_empty());
    }

    #[test]
    fn a_drop_on_an_own_axis_puts_the_curves_on_that_axis() {
        let mut p = pane(3);
        let a = p.items[0].id;
        p.drop(Dragged::Item(p.items[1].id), Target::Join(a), GroupMode::Shared);
        assert_eq!(p.item(a).unwrap().mode, GroupMode::Shared);
        assert!(p.drop(
            Dragged::Series(key(2)),
            Target::JoinAxis { item: a, onto: Some(key(0)), side: AxisSide::Middle },
            USUAL
        ));
        assert_eq!(shape(&p), [vec![0, 1, 2]]);
        assert_eq!(p.item(a).unwrap().axes, [vec![key(0), key(2)]]);
        assert!(p.drop(
            Dragged::Member(a, key(1)),
            Target::JoinAxis { item: a, onto: Some(key(0)), side: AxisSide::Middle },
            USUAL
        ));
        assert_eq!(p.item(a).unwrap().mode, GroupMode::Same);
        assert!(p.item(a).unwrap().axes.is_empty());
    }

    #[test]
    fn a_drop_on_a_band_axis_puts_the_curves_in_that_band() {
        let mut p = pane(3);
        let a = p.items[0].id;
        p.drop(Dragged::Item(p.items[1].id), Target::Join(a), GroupMode::Separate);
        assert_eq!(p.item(a).unwrap().mode, GroupMode::Separate);
        assert!(p.drop(
            Dragged::Series(key(2)),
            Target::JoinAxis { item: a, onto: Some(key(0)), side: AxisSide::Middle },
            USUAL
        ));
        assert_eq!(p.item(a).unwrap().bands_of(), [vec![key(0), key(2)], vec![key(1)]]);
    }

    #[test]
    fn a_drop_on_the_common_axis_joins_without_an_own_axis() {
        let mut p = pane(2);
        let a = p.items[0].id;
        p.drop(Dragged::Series(key(7)), Target::Join(a), GroupMode::Same);
        assert!(p.drop(
            Dragged::Series(key(8)),
            Target::JoinAxis { item: a, onto: Some(key(0)), side: AxisSide::Middle },
            USUAL
        ));
        assert_eq!(shape(&p), [vec![0, 7, 8], vec![1]]);
        assert!(p.item(a).unwrap().axes.is_empty());
        assert_eq!(p.item(a).unwrap().mode, GroupMode::Same);
    }

    #[test]
    fn a_drop_on_an_outer_fifth_makes_a_new_axis_and_shared_mode() {
        let mut p = pane(2);
        let a = p.items[0].id;
        p.drop(Dragged::Series(key(7)), Target::Join(a), GroupMode::Same);
        assert_eq!(p.item(a).unwrap().mode, GroupMode::Same);
        assert!(p.drop(
            Dragged::Series(key(1)),
            Target::JoinAxis { item: a, onto: Some(key(0)), side: AxisSide::Left },
            USUAL
        ));
        let item = p.item(a).unwrap();
        assert_eq!(item.mode, GroupMode::Shared);
        assert_eq!(item.axes, [vec![key(0), key(7)]]);
        assert_eq!(item.axis_order.first().copied(), Some(key(1)));
        assert!(p.drop(
            Dragged::Member(a, key(1)),
            Target::JoinAxis { item: a, onto: Some(key(0)), side: AxisSide::Middle },
            USUAL
        ));
        assert_eq!(p.item(a).unwrap().mode, GroupMode::Same);
    }

    #[test]
    fn a_drop_on_the_right_fifth_puts_the_new_axis_after() {
        let mut p = pane(2);
        let a = p.items[0].id;
        p.drop(Dragged::Series(key(7)), Target::Join(a), GroupMode::Same);
        assert!(p.drop(
            Dragged::Series(key(1)),
            Target::JoinAxis { item: a, onto: Some(key(0)), side: AxisSide::Right },
            USUAL
        ));
        let item = p.item(a).unwrap();
        assert_eq!(item.mode, GroupMode::Shared);
        assert_eq!(item.axis_order.last().copied(), Some(key(1)));
    }

    #[test]
    fn switching_to_a_common_y_axis_forgets_the_axis_groups() {
        let mut p = pane(2);
        let a = p.items[0].id;
        p.drop(Dragged::Series(key(7)), Target::Join(a), GroupMode::Same);
        assert!(p.drop(
            Dragged::Series(key(1)),
            Target::JoinAxis { item: a, onto: Some(key(0)), side: AxisSide::Left },
            USUAL
        ));
        assert!(!p.item(a).unwrap().axes.is_empty());
        p.item_mut(a).unwrap().set_mode(GroupMode::Same);
        let item = p.item(a).unwrap();
        assert_eq!(item.mode, GroupMode::Same);
        assert!(item.axes.is_empty());
        assert!(item.axis_order.is_empty());
    }

    #[test]
    fn an_axis_dropped_on_another_puts_its_curves_there() {
        let mut p = pane(3);
        let a = p.items[0].id;
        let (b, c) = (p.items[1].id, p.items[2].id);
        p.drop(Dragged::Item(b), Target::Join(a), GroupMode::Shared);
        p.drop(Dragged::Item(c), Target::Join(a), GroupMode::Shared);
        assert_eq!(p.item(a).unwrap().mode, GroupMode::Shared);
        assert!(p.drop(
            Dragged::Axis(a, key(1)),
            Target::JoinAxis { item: a, onto: Some(key(0)), side: AxisSide::Middle },
            USUAL
        ));
        assert_eq!(p.item(a).unwrap().axes, [vec![key(0), key(1)]]);
        assert!(p.drop(
            Dragged::Axis(a, key(2)),
            Target::JoinAxis { item: a, onto: Some(key(0)), side: AxisSide::Middle },
            USUAL
        ));
        assert_eq!(p.item(a).unwrap().mode, GroupMode::Same);
    }

    #[test]
    fn an_axis_dropped_on_a_fifth_stands_beside_the_other() {
        let mut p = pane(3);
        let a = p.items[0].id;
        let (b, c) = (p.items[1].id, p.items[2].id);
        p.drop(Dragged::Item(b), Target::Join(a), GroupMode::Shared);
        p.drop(Dragged::Item(c), Target::Join(a), GroupMode::Shared);
        assert!(p.drop(
            Dragged::Axis(a, key(2)),
            Target::JoinAxis { item: a, onto: Some(key(0)), side: AxisSide::Left },
            USUAL
        ));
        assert_eq!(p.item(a).unwrap().mode, GroupMode::Shared);
        assert_eq!(p.item(a).unwrap().axis_order.first().copied(), Some(key(2)));
    }
}
