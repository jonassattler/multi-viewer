//! What the plot pane holds, apart from how it is drawn: a vertical stack of items, each a
//! plot of one series or a group of plots, and the moves a drag can make on it.

use crate::files::{FileId, SeriesKey};

pub type ItemId = u64;

/// How a group draws its plots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
            GroupMode::Separate => "Separate Y Axis",
            GroupMode::Same => "Same Y Axis",
            GroupMode::Shared => "Shared Y Axis",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            GroupMode::Separate => "Every plot in a band of its own, one below the other",
            GroupMode::Same => "All plots in one window, against one y axis",
            GroupMode::Shared => "All plots in one window, each against a y axis of its own",
        }
    }

    /// The same of their x axis, in the Analysis tab.
    pub fn x_label(self) -> &'static str {
        match self {
            GroupMode::Separate => "Separate X Axis",
            GroupMode::Same => "Same X Axis",
            GroupMode::Shared => "Shared X Axis",
        }
    }

    pub fn x_hint(self) -> &'static str {
        match self {
            GroupMode::Separate => "Every plot in a band of its own, moved and zoomed by itself",
            GroupMode::Same => "All plots against one x axis",
            GroupMode::Shared => "All plots in one window, each against an x axis of its own",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: ItemId,
    pub members: Vec<SeriesKey>,
    pub mode: GroupMode,
    /// The same of their x axis. Over time there is one for all; in the Analysis tab
    /// [`Item::can`] says what goes with what.
    pub x_mode: GroupMode,
    /// Whether an axis, x or y, is logarithmic, where that was said and not left to the script.
    pub log: [Option<bool>; 2],
    /// Only its header is shown.
    pub collapsed: bool,
}

impl Item {
    pub fn new(id: ItemId, members: Vec<SeriesKey>) -> Item {
        let (mode, x_mode) = (GroupMode::default(), GroupMode::Same);
        Item { id, members, mode, x_mode, log: [None; 2], collapsed: false }
    }

    /// Whether plots can have these axes, y and x: an x axis each in one window is only where
    /// there is one window, and an x that is moved by itself only where there are several.
    pub fn can(mode: GroupMode, x_mode: GroupMode) -> bool {
        match x_mode {
            GroupMode::Same => true,
            GroupMode::Shared => mode != GroupMode::Separate,
            GroupMode::Separate => mode == GroupMode::Separate,
        }
    }

    /// Set how its y axes are; the x axes are one if they cannot be as they were.
    pub fn set_mode(&mut self, mode: GroupMode) {
        self.mode = mode;
        if !Item::can(mode, self.x_mode) {
            self.x_mode = GroupMode::Same;
        }
    }

    /// Set how its x axes are. Each by itself needs a band for every plot.
    pub fn set_x_mode(&mut self, x_mode: GroupMode) {
        if x_mode == GroupMode::Separate {
            self.mode = GroupMode::Separate;
        }
        if Item::can(self.mode, x_mode) {
            self.x_mode = x_mode;
        }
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
                self.drop(Dragged::Member(id, key), Target::Insert(at + 1))
            }
            _ => false,
        }
    }

    /// Apply a drop; whether anything changed.
    pub fn drop(&mut self, dragged: Dragged, target: Target) -> bool {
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
    fn the_axes_of_a_group_go_together() {
        use GroupMode::{Same, Separate, Shared};
        let mut item = Item::new(1, vec![key(0), key(1)]);
        let mut set = |of: &dyn Fn(&mut Item)| {
            of(&mut item);
            assert!(Item::can(item.mode, item.x_mode));
            (item.mode, item.x_mode)
        };
        assert_eq!(set(&|_| ()), (Separate, Same));
        assert_eq!(set(&|i| i.set_x_mode(Shared)), (Separate, Same), "there is no one window");
        assert_eq!(set(&|i| i.set_mode(Shared)), (Shared, Same));
        assert_eq!(set(&|i| i.set_x_mode(Shared)), (Shared, Shared));
        assert_eq!(set(&|i| i.set_mode(Same)), (Same, Shared));
        assert_eq!(set(&|i| i.set_x_mode(Separate)), (Separate, Separate));
        assert_eq!(set(&|i| i.set_mode(Same)), (Same, Same));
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
        assert!(p.drop(Dragged::Item(last), Target::Join(first)));
        p.add_below(key(8), key(2));
        assert_eq!(shape(&p), [vec![0, 2], vec![8], vec![7], vec![1]]);
        p.add_below(key(9), key(5));
        assert_eq!(shape(&p).last(), Some(&vec![9]), "below nothing: at the bottom");
    }

    #[test]
    fn items_move_between_others() {
        let mut p = pane(4);
        let id = p.items[0].id;
        assert!(p.drop(Dragged::Item(id), Target::Insert(3)));
        assert_eq!(shape(&p), [vec![1], vec![2], vec![0], vec![3]]);
        // Dropped next to itself: nothing to do.
        assert!(!p.drop(Dragged::Item(id), Target::Insert(2)));
        assert!(!p.drop(Dragged::Item(id), Target::Insert(3)));
        assert!(p.drop(Dragged::Item(id), Target::Insert(0)));
        assert_eq!(shape(&p), [vec![0], vec![1], vec![2], vec![3]]);
        assert!(p.drop(Dragged::Item(id), Target::Insert(99)));
        assert_eq!(shape(&p), [vec![1], vec![2], vec![3], vec![0]]);
    }

    #[test]
    fn dropping_onto_a_plot_makes_a_group() {
        let mut p = pane(3);
        let (a, c) = (p.items[0].id, p.items[2].id);
        assert!(p.drop(Dragged::Item(c), Target::Join(a)));
        assert_eq!(shape(&p), [vec![0, 2], vec![1]]);
        assert!(p.items[0].is_group());
        assert!(!p.drop(Dragged::Item(a), Target::Join(a)));
        // A group dropped onto a plot brings all its plots.
        let b = p.items[1].id;
        assert!(p.drop(Dragged::Item(a), Target::Join(b)));
        assert_eq!(shape(&p), [vec![1, 0, 2]]);
    }

    #[test]
    fn a_plot_dragged_out_of_a_group_stands_alone() {
        let mut p = pane(3);
        let (a, b) = (p.items[0].id, p.items[1].id);
        p.drop(Dragged::Item(b), Target::Join(a));
        assert_eq!(shape(&p), [vec![0, 1], vec![2]]);
        assert!(p.drop(Dragged::Member(a, key(0)), Target::Insert(2)));
        assert_eq!(shape(&p), [vec![1], vec![2], vec![0]]);
        // The group of one left behind is a plot again, with the group's id.
        assert_eq!(p.items[0].id, a);
        assert!(!p.items[0].is_group());
    }

    #[test]
    fn a_detached_plot_stands_right_below_its_group() {
        let mut p = pane(4);
        let ids: Vec<_> = p.items.iter().map(|i| i.id).collect();
        p.drop(Dragged::Item(ids[1]), Target::Join(ids[0]));
        p.drop(Dragged::Item(ids[2]), Target::Join(ids[0]));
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
        p.drop(Dragged::Item(ids[1]), Target::Join(ids[0]));
        p.drop(Dragged::Item(ids[3]), Target::Join(ids[2]));
        assert_eq!(shape(&p), [vec![0, 1], vec![2, 3]]);
        assert!(p.drop(Dragged::Member(ids[0], key(1)), Target::Join(ids[2])));
        assert_eq!(shape(&p), [vec![0], vec![2, 3, 1]]);
        assert!(!p.drop(Dragged::Member(ids[2], key(1)), Target::Join(ids[2])));
    }

    #[test]
    fn series_from_the_tree() {
        let mut p = pane(2);
        let a = p.items[0].id;
        assert!(p.drop(Dragged::Series(key(7)), Target::Insert(1)));
        assert_eq!(shape(&p), [vec![0], vec![7], vec![1]]);
        assert!(p.drop(Dragged::Series(key(8)), Target::Join(a)));
        assert_eq!(shape(&p), [vec![0, 8], vec![7], vec![1]]);
        // One already plotted moves rather than doubling.
        assert!(p.drop(Dragged::Series(key(1)), Target::Join(a)));
        assert_eq!(shape(&p), [vec![0, 8, 1], vec![7]]);
        assert_eq!(p.count(), 4);
    }

    #[test]
    fn removing_and_ungrouping() {
        let mut p = pane(3);
        let (a, b) = (p.items[0].id, p.items[1].id);
        p.drop(Dragged::Item(b), Target::Join(a));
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
