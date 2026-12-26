//! What the plot pane holds, apart from how it is drawn: a vertical stack of items, each a
//! plot of one series or a group of plots, and the moves a drag can make on it.

use serde::{Deserialize, Serialize};

use crate::files::{FileId, SeriesKey};
use crate::tr;

pub type ItemId = u64;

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
}

impl Item {
    pub fn new(id: ItemId, members: Vec<SeriesKey>) -> Item {
        let (mode, arrangement) = (GroupMode::default(), Arrangement::default());
        Item { id, members, mode, arrangement, log: [None; 2], collapsed: false }
    }

    pub fn is_group(&self) -> bool {
        self.members.len() > 1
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
}

/// Where it is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Between items: before the item at this index, or at the end.
    Insert(usize),
    /// Onto an item, to join it.
    Join(ItemId),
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
            Dragged::Member(..) | Dragged::Series(_) => None,
        };
        moved.filter(|item| item.id != onto.id).map(|item| item.mode).or(Some(usual))
    }

    /// Apply a drop, with the group it may make of two plots drawn as `usual`; whether anything
    /// changed.
    pub fn drop(&mut self, dragged: Dragged, target: Target, usual: GroupMode) -> bool {
        let made = match target {
            Target::Join(onto) => self.mode_joined(dragged, onto, usual).map(|mode| (onto, mode)),
            Target::Insert(_) => None,
        };
        let done = self.put(dragged, target);
        if let Some((onto, mode)) = made.filter(|_| done) {
            if let Some(item) = self.item_mut(onto) {
                item.mode = mode;
            }
        }
        done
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
}
