//! The channel browser's view: dimensions, search, filters, tabs, grouping, colour and sort.
//!
//! What is shown of a series is a [`ChannelRecord`]. [`ViewSpec`] says how those are found
//! and arranged; [`list`] turns them into the rows of a list or a tree.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use crate::files::SeriesKey;
use crate::search::Pattern;

pub mod list;

/// A dimension the browser groups, sorts, colours and searches by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dimension {
    File,
    Channel,
    Unit,
}

impl Dimension {
    pub const ALL: [Dimension; 3] = [Dimension::File, Dimension::Channel, Dimension::Unit];

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "file" | "datei" | "d" => Some(Self::File),
            "channel" | "kanal" | "k" => Some(Self::Channel),
            "unit" | "einheit" | "u" => Some(Self::Unit),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Channel => "channel",
            Self::Unit => "unit",
        }
    }
}

/// List or tree: both show the same channels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Layout {
    #[default]
    List,
    Tree,
}

/// Which field the search looks at. One of these is on, or none: then the text is sought in all three.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SearchScope {
    pub channel: bool,
    pub file: bool,
    pub unit: bool,
}

impl Default for SearchScope {
    fn default() -> Self {
        Self { channel: true, file: false, unit: false }
    }
}

impl SearchScope {
    pub fn only(dimension: Dimension) -> Self {
        Self {
            channel: dimension == Dimension::Channel,
            file: dimension == Dimension::File,
            unit: dimension == Dimension::Unit,
        }
    }

    pub fn dimension(self) -> Dimension {
        if self.file {
            Dimension::File
        } else if self.unit {
            Dimension::Unit
        } else {
            Dimension::Channel
        }
    }

    pub fn set_only(&mut self, dimension: Dimension) {
        *self = Self::only(dimension);
    }

    pub fn clear(&mut self) {
        *self = Self { channel: false, file: false, unit: false };
    }

    fn any(self) -> bool {
        self.channel || self.file || self.unit
    }
}

/// What a series is in the browser: its identity, and the values of the three dimensions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelRecord {
    pub key: SeriesKey,
    pub file_order: usize,
    pub channel_order: usize,
    pub file_name: String,
    /// The alias of the file, if it has one. Search by file looks at it when aliases are on.
    pub file_alias: Option<String>,
    pub raw_name: String,
    pub alias: Option<String>,
    pub comment: Option<String>,
    pub unit: String,
    pub unit_ucum: Option<String>,
}

impl ChannelRecord {
    pub fn unit_label(unit: &str, empty: &str) -> String {
        if unit.trim().is_empty() {
            empty.to_owned()
        } else {
            unit.to_owned()
        }
    }

    pub fn value(&self, dimension: Dimension) -> &str {
        match dimension {
            Dimension::File => &self.file_name,
            Dimension::Channel => &self.raw_name,
            Dimension::Unit => &self.unit,
        }
    }

    /// Whether the search finds this record in the fields `scope` names. None of them: all three.
    pub fn matches_query(&self, pattern: &Pattern, scope: SearchScope, by_alias: bool) -> bool {
        if pattern.is_empty() {
            return true;
        }
        let scope =
            if scope.any() { scope } else { SearchScope { channel: true, file: true, unit: true } };
        if scope.channel {
            let named = match self.alias.as_deref().filter(|_| by_alias) {
                Some(alias) => pattern.matches(alias) || pattern.matches(&self.raw_name),
                None => pattern.matches(&self.raw_name),
            };
            if named || self.comment.as_deref().is_some_and(|c| pattern.matches(c)) {
                return true;
            }
        }
        if scope.file
            && (pattern.matches(&self.file_name)
                || self
                    .file_alias
                    .as_deref()
                    .filter(|_| by_alias)
                    .is_some_and(|alias| pattern.matches(alias)))
        {
            return true;
        }
        scope.unit
            && (pattern.matches(&self.unit)
                || self.unit_ucum.as_deref().is_some_and(|u| pattern.matches(u)))
    }

    pub fn matches_filter(&self, filter: &ValueFilter) -> bool {
        filter.accepts(Dimension::File, &self.file_name)
            && filter.accepts(Dimension::Channel, &self.raw_name)
            && filter.accepts(Dimension::Unit, &self.unit)
            && filter.accepts_channel(self.key)
    }
}

/// Allow and hide values of a dimension, and hide or keep channel identities.
#[derive(Clone, Debug, Default)]
pub struct ValueFilter {
    allow: HashMap<Dimension, HashSet<String>>,
    deny: HashMap<Dimension, HashSet<String>>,
    allow_ids: Option<HashSet<SeriesKey>>,
    deny_ids: HashSet<SeriesKey>,
}

impl PartialEq for ValueFilter {
    fn eq(&self, other: &Self) -> bool {
        self.allow == other.allow
            && self.deny == other.deny
            && self.allow_ids == other.allow_ids
            && self.deny_ids == other.deny_ids
    }
}

impl Eq for ValueFilter {}

impl Hash for ValueFilter {
    fn hash<H: Hasher>(&self, state: &mut H) {
        hash_map(&self.allow, state);
        hash_map(&self.deny, state);
        match &self.allow_ids {
            Some(ids) => {
                true.hash(state);
                hash_set(ids, state);
            }
            None => false.hash(state),
        }
        hash_set(&self.deny_ids, state);
    }
}

fn hash_map<H: Hasher>(map: &HashMap<Dimension, HashSet<String>>, state: &mut H) {
    let mut keys: Vec<_> = map.keys().copied().collect();
    keys.sort_by_key(|d| d.key());
    keys.len().hash(state);
    for key in keys {
        key.hash(state);
        hash_set(&map[&key], state);
    }
}

fn hash_set<T: Hash + Ord, H: Hasher>(set: &HashSet<T>, state: &mut H) {
    let mut items: Vec<_> = set.iter().collect();
    items.sort();
    items.hash(state);
}

impl ValueFilter {
    pub fn allow_only(&mut self, dimension: Dimension, value: String) {
        if let Some(deny) = self.deny.get_mut(&dimension) {
            deny.remove(&value);
            if deny.is_empty() {
                self.deny.remove(&dimension);
            }
        }
        self.allow.insert(dimension, HashSet::from([value]));
    }

    pub fn hide(&mut self, dimension: Dimension, value: String) {
        if let Some(allow) = self.allow.get_mut(&dimension) {
            allow.remove(&value);
            if allow.is_empty() {
                self.allow.remove(&dimension);
            }
        }
        self.deny.entry(dimension).or_default().insert(value);
    }

    pub fn clear_dimension(&mut self, dimension: Dimension) {
        self.allow.remove(&dimension);
        self.deny.remove(&dimension);
    }

    pub fn clear(&mut self) {
        self.allow.clear();
        self.deny.clear();
        self.allow_ids = None;
        self.deny_ids.clear();
    }

    pub fn hide_channels(&mut self, ids: &[SeriesKey]) {
        if let Some(allow) = self.allow_ids.as_mut() {
            for id in ids {
                allow.remove(id);
            }
            if allow.is_empty() {
                self.allow_ids = None;
            }
        }
        for id in ids {
            self.deny_ids.insert(*id);
        }
    }

    pub fn allow_only_channels(&mut self, ids: &[SeriesKey]) {
        for id in ids {
            self.deny_ids.remove(id);
        }
        self.allow_ids = Some(ids.iter().copied().collect());
    }

    pub fn accepts_channel(&self, key: SeriesKey) -> bool {
        if let Some(allow) = &self.allow_ids {
            if !allow.contains(&key) {
                return false;
            }
        }
        !self.deny_ids.contains(&key)
    }

    pub fn accepts(&self, dimension: Dimension, value: &str) -> bool {
        if let Some(allow) = self.allow.get(&dimension) {
            if !allow.contains(value) {
                return false;
            }
        }
        if let Some(deny) = self.deny.get(&dimension) {
            if deny.contains(value) {
                return false;
            }
        }
        true
    }

    pub fn is_empty(&self) -> bool {
        self.allow.values().all(HashSet::is_empty)
            && self.deny.values().all(HashSet::is_empty)
            && self.allow_ids.is_none()
            && self.deny_ids.is_empty()
    }

    pub fn chips(&self) -> Vec<FilterChip> {
        let mut chips = Vec::new();
        for dimension in Dimension::ALL {
            if let Some(allow) = self.allow.get(&dimension) {
                let mut values: Vec<_> = allow.iter().cloned().collect();
                values.sort_by_key(|value| value.to_lowercase());
                for value in values {
                    chips.push(FilterChip {
                        kind: FilterChipKind::Dimension { dimension, value, hide: false },
                    });
                }
            }
            if let Some(deny) = self.deny.get(&dimension) {
                let mut values: Vec<_> = deny.iter().cloned().collect();
                values.sort_by_key(|value| value.to_lowercase());
                for value in values {
                    chips.push(FilterChip {
                        kind: FilterChipKind::Dimension { dimension, value, hide: true },
                    });
                }
            }
        }
        if let Some(allow) = &self.allow_ids {
            chips.push(FilterChip {
                kind: FilterChipKind::Channels { exclusive: true, count: allow.len() },
            });
        }
        if !self.deny_ids.is_empty() {
            chips.push(FilterChip {
                kind: FilterChipKind::Channels { exclusive: false, count: self.deny_ids.len() },
            });
        }
        chips
    }

    pub fn remove_chip_kind(&mut self, kind: &FilterChipKind) {
        match kind {
            FilterChipKind::Dimension { dimension, value, hide } => {
                if *hide {
                    if let Some(deny) = self.deny.get_mut(dimension) {
                        deny.remove(value);
                        if deny.is_empty() {
                            self.deny.remove(dimension);
                        }
                    }
                } else if let Some(allow) = self.allow.get_mut(dimension) {
                    allow.remove(value);
                    if allow.is_empty() {
                        self.allow.remove(dimension);
                    }
                }
            }
            FilterChipKind::Channels { exclusive: true, .. } => {
                self.allow_ids = None;
            }
            FilterChipKind::Channels { exclusive: false, .. } => {
                self.deny_ids.clear();
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FilterChipKind {
    Dimension { dimension: Dimension, value: String, hide: bool },
    Channels { exclusive: bool, count: usize },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FilterChip {
    pub kind: FilterChipKind,
}

/// How the browser looks at the open files.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ViewSpec {
    pub layout: Layout,
    pub tab_dimension: Option<Dimension>,
    pub tab_selection: Vec<String>,
    pub group_by: Vec<Dimension>,
    pub color_by: Vec<Dimension>,
    pub sort_by: Vec<Dimension>,
    /// Reverse the chosen sort. Without a sort dimension the file order stays.
    pub sort_desc: bool,
    pub search: SearchScope,
    pub filter: ValueFilter,
}

impl Default for ViewSpec {
    fn default() -> Self {
        Self {
            layout: Layout::Tree,
            tab_dimension: None,
            tab_selection: Vec::new(),
            group_by: Vec::new(),
            color_by: Vec::new(),
            sort_by: Vec::new(),
            sort_desc: false,
            search: SearchScope::default(),
            filter: ValueFilter::default(),
        }
    }
}

impl ViewSpec {
    pub fn set_search_dimension(&mut self, dimension: Dimension) {
        self.search.set_only(dimension);
    }

    /// The chosen field again: no switch is on, and the text is sought in all three.
    pub fn clear_search_dimension(&mut self) {
        self.search.clear();
    }

    /// Tree without a group is grouped by file, as SignalScope has it.
    pub fn tree_group_by(&self) -> Vec<Dimension> {
        if self.layout == Layout::Tree && self.group_by.is_empty() {
            vec![Dimension::File]
        } else {
            self.group_by.clone()
        }
    }

    pub fn click_tab(&mut self, value: &str, toggle: bool) {
        if value.is_empty() {
            self.tab_selection.clear();
            return;
        }
        if toggle {
            if let Some(index) = self.tab_selection.iter().position(|item| item == value) {
                self.tab_selection.remove(index);
            } else {
                self.tab_selection.push(value.to_owned());
            }
            return;
        }
        if self.tab_selection.len() == 1 && self.tab_selection[0] == value {
            self.tab_selection.clear();
            return;
        }
        self.tab_selection = vec![value.to_owned()];
    }

    pub fn tab_is_selected(&self, value: &str) -> bool {
        self.tab_selection.iter().any(|item| item == value)
    }

    pub fn prune_tab_selection(&mut self, available: &[String]) {
        self.tab_selection.retain(|value| available.iter().any(|tab| tab == value));
    }

    pub fn accepts_tab(&self, record: &ChannelRecord) -> bool {
        let Some(dimension) = self.tab_dimension else {
            return true;
        };
        if self.tab_selection.is_empty() {
            return true;
        }
        self.tab_is_selected(record.value(dimension))
    }

    /// Dimensions not yet in `used`, in the order Datei, Kanal, Einheit.
    pub fn remaining(used: &[Dimension]) -> Vec<Dimension> {
        Dimension::ALL.into_iter().filter(|dimension| !used.contains(dimension)).collect()
    }
}

pub fn color_key(record: &ChannelRecord, dims: &[Dimension]) -> String {
    dims.iter().map(|dimension| record.value(*dimension).to_owned()).collect::<Vec<_>>().join(" / ")
}

/// Twenty colours, of Carbon's categorical palette and its neighbours, for labels.
pub const COLOR_PALETTE: [u32; 20] = [
    0x6929c4, 0x1192e8, 0x005d5d, 0x9f1853, 0xfa4d56, 0x198038, 0x002d9c, 0xee5396, 0xb28600,
    0x009d9a, 0x8a3800, 0xa56eff, 0x00539a, 0xee538b, 0x08bdba, 0x8a3ffc, 0x33b1ff, 0x007d79,
    0xff7eb6, 0x6fdc8c,
];

/// Dark or light ink, whichever reads better on `rgb`.
pub fn ink_on(rgb: u32) -> u32 {
    let contrast = |ink: u32| {
        let (hi, lo) = {
            let a = luminance(ink);
            let b = luminance(rgb);
            if a > b {
                (a, b)
            } else {
                (b, a)
            }
        };
        (hi + 0.05) / (lo + 0.05)
    };
    if contrast(0x161616) >= contrast(0xffffff) {
        0x161616
    } else {
        0xffffff
    }
}

fn luminance(rgb: u32) -> f64 {
    let channel = |shift: u32| {
        let c = f64::from((rgb >> shift) & 0xff) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

pub fn color_index(value: &str) -> usize {
    let mut hash: u32 = 2166136261;
    for byte in value.to_lowercase().as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16777619);
    }
    (hash as usize) % COLOR_PALETTE.len()
}

pub fn tab_values(records: &[ChannelRecord], dimension: Dimension) -> Vec<String> {
    let mut values = BTreeSet::new();
    for record in records {
        values.insert(record.value(dimension).to_owned());
    }
    let mut list: Vec<_> = values.into_iter().collect();
    list.sort_by(|left, right| {
        left.to_lowercase().cmp(&right.to_lowercase()).then(left.cmp(right))
    });
    list
}

pub fn sort_records(records: &mut [ChannelRecord], sort_by: &[Dimension], descending: bool) {
    records.sort_by(|left, right| {
        let order = if sort_by.is_empty() {
            left.file_order
                .cmp(&right.file_order)
                .then(left.channel_order.cmp(&right.channel_order))
        } else {
            let mut order = std::cmp::Ordering::Equal;
            for dimension in sort_by {
                order = left
                    .value(*dimension)
                    .to_lowercase()
                    .cmp(&right.value(*dimension).to_lowercase())
                    .then(left.value(*dimension).cmp(right.value(*dimension)));
                if order != std::cmp::Ordering::Equal {
                    break;
                }
            }
            if order == std::cmp::Ordering::Equal {
                left.file_order
                    .cmp(&right.file_order)
                    .then(left.channel_order.cmp(&right.channel_order))
            } else {
                order
            }
        };
        if descending && !sort_by.is_empty() {
            order.reverse()
        } else {
            order
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::FileId;
    use tsmodel::SeriesId;

    fn key(file: FileId, series: u32) -> SeriesKey {
        SeriesKey { file, series: SeriesId(series) }
    }

    fn record(file: &str, name: &str, unit: &str) -> ChannelRecord {
        ChannelRecord {
            key: key(1, 0),
            file_order: 0,
            channel_order: 0,
            file_name: file.to_owned(),
            file_alias: None,
            raw_name: name.to_owned(),
            alias: None,
            comment: None,
            unit: ChannelRecord::unit_label(unit, "(no unit)"),
            unit_ucum: None,
        }
    }

    #[test]
    fn search_scope_is_exclusive() {
        let mut scope = SearchScope::default();
        assert!(scope.channel);
        scope.set_only(Dimension::File);
        assert!(scope.file && !scope.channel && !scope.unit);
        scope.set_only(Dimension::Unit);
        assert!(scope.unit && !scope.file);
        scope.clear();
        assert!(!scope.channel && !scope.file && !scope.unit);
    }

    #[test]
    fn empty_unit_gets_the_empty_label() {
        assert_eq!(ChannelRecord::unit_label("", "(no unit)"), "(no unit)");
        assert_eq!(ChannelRecord::unit_label("N", "(no unit)"), "N");
    }

    #[test]
    fn wildcards_respect_scope() {
        let item = record("lauf_a.rsp", "VehicleSpeed", "km/h");
        let speed = Pattern::new("speed", false);
        let lauf = Pattern::new("lauf", false);
        let unit = Pattern::new("km*", false);
        assert!(item.matches_query(&speed, SearchScope::only(Dimension::Channel), false));
        assert!(!item.matches_query(&lauf, SearchScope::only(Dimension::Channel), false));
        assert!(item.matches_query(&lauf, SearchScope::only(Dimension::File), false));
        assert!(item.matches_query(&unit, SearchScope::only(Dimension::Unit), false));
        let wild = Pattern::new("veh*speed", false);
        assert!(item.matches_query(&wild, SearchScope::only(Dimension::Channel), false));
        let none = SearchScope { channel: false, file: false, unit: false };
        assert!(item.matches_query(&lauf, none, false));
        assert!(item.matches_query(&unit, none, false));
        assert!(item.matches_query(&speed, none, false));
    }

    #[test]
    fn a_file_search_finds_the_alias_when_aliases_are_on() {
        let mut item = record("lauf_a.rsp", "VehicleSpeed", "km/h");
        item.file_alias = Some("Monday".into());
        let monday = Pattern::new("monday", false);
        let file = SearchScope::only(Dimension::File);
        assert!(item.matches_query(&monday, file, true));
        assert!(!item.matches_query(&monday, file, false));
        let lauf = Pattern::new("lauf", false);
        assert!(item.matches_query(&lauf, file, false));
    }

    #[test]
    fn click_tab_selects_one_or_toggles() {
        let mut spec = ViewSpec::default();
        spec.click_tab("N", false);
        assert_eq!(spec.tab_selection, vec!["N".to_owned()]);
        spec.click_tab("Nm", true);
        assert_eq!(spec.tab_selection, vec!["N".to_owned(), "Nm".to_owned()]);
        spec.click_tab("N", true);
        assert_eq!(spec.tab_selection, vec!["Nm".to_owned()]);
        spec.click_tab("Nm", true);
        assert!(spec.tab_selection.is_empty());
        spec.click_tab("kN", false);
        spec.click_tab("", false);
        assert!(spec.tab_selection.is_empty());
        spec.click_tab("N", false);
        spec.click_tab("N", false);
        assert!(spec.tab_selection.is_empty());
    }

    #[test]
    fn palette_has_twenty_colours() {
        assert_eq!(COLOR_PALETTE.len(), 20);
        let mut unique = COLOR_PALETTE.to_vec();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 20);
        assert_ne!(color_index("lauf_a.rsp"), color_index("lauf_b.mf4"));
        assert_eq!(ink_on(0x002d9c), 0xffffff);
        assert_eq!(ink_on(0x6fdc8c), 0x161616);
    }

    #[test]
    fn channel_identity_filter_hides_and_keeps() {
        let mut filter = ValueFilter::default();
        let fx = key(1, 0);
        let fy = key(1, 1);
        let same_name = key(2, 0);
        filter.hide_channels(&[fx]);
        assert!(!filter.accepts_channel(fx));
        assert!(filter.accepts_channel(fy));
        assert!(filter.accepts_channel(same_name));
        filter.allow_only_channels(&[fy, same_name]);
        assert!(!filter.accepts_channel(fx));
        assert!(filter.accepts_channel(fy));
        let chips = filter.chips();
        assert!(chips.iter().any(|chip| matches!(
            chip.kind,
            FilterChipKind::Channels { exclusive: true, count: 2 }
        )));
        filter.clear();
        assert!(filter.accepts_channel(fx));
    }

    #[test]
    fn taking_the_last_chip_leaves_the_filter_empty() {
        let mut filter = ValueFilter::default();
        filter.allow_only(Dimension::Channel, "time".to_owned());
        assert!(!filter.is_empty());
        let chip = filter.chips().into_iter().next().expect("one chip");
        filter.remove_chip_kind(&chip.kind);
        assert!(filter.is_empty());
        assert!(filter.chips().is_empty());
        assert!(filter.accepts(Dimension::Channel, "value"));
    }

    #[test]
    fn tree_without_group_defaults_to_file() {
        let spec = ViewSpec::default();
        assert_eq!(spec.layout, Layout::Tree);
        assert_eq!(spec.tree_group_by(), vec![Dimension::File]);
        let mut list = spec;
        list.layout = Layout::List;
        assert!(list.tree_group_by().is_empty());
    }

    #[test]
    fn a_cascade_keeps_the_dimensions_still_unused() {
        assert_eq!(ViewSpec::remaining(&[]), Dimension::ALL);
        assert_eq!(
            ViewSpec::remaining(&[Dimension::File]),
            vec![Dimension::Channel, Dimension::Unit]
        );
        assert_eq!(
            ViewSpec::remaining(&[Dimension::File, Dimension::Unit]),
            vec![Dimension::Channel]
        );
    }
}
