//! The channel browser's view: dimensions, search, filters, tabs, groups, colors and sort.
//!
//! What is listed of a series is a [`ChannelRecord`]. [`ViewSpec`] says which of them are found and
//! how they are arranged; [`list`] sorts them and puts them into groups.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};
use tsmodel::{Dataset, GroupId};

use crate::files::{FileId, SeriesKey};
use crate::names::{Name, WITHIN};
use crate::search::Pattern;

pub mod label;
pub mod list;

/// What the browser groups, sorts, colors and searches by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dimension {
    File,
    /// What a file has its series in: the folders of an HDF5 file, the channel groups of an MDF file.
    Group,
    Unit,
    Channel,
}

impl Dimension {
    /// In the order they are offered in everywhere.
    pub const ALL: [Dimension; 4] =
        [Dimension::File, Dimension::Group, Dimension::Unit, Dimension::Channel];

    /// Those there are to choose from: groups only where a file that is open has some.
    pub fn there(groups: bool) -> Vec<Dimension> {
        Dimension::ALL.into_iter().filter(|d| groups || *d != Dimension::Group).collect()
    }
}

/// The dimensions in the order the user has them in, and which of them are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Levels(pub [(Dimension, bool); Dimension::ALL.len()]);

impl Levels {
    pub const NONE: Levels = Levels::each(false);
    pub const ALL: Levels = Levels::each(true);

    const fn each(on: bool) -> Levels {
        let [file, group, unit, channel] = Dimension::ALL;
        Levels([(file, on), (group, on), (unit, on), (channel, on)])
    }

    /// These are on, in this order, and the others come after them.
    pub fn of(on: &[Dimension]) -> Levels {
        let mut all = Levels::ALL.0.map(|(dimension, _)| (dimension, on.contains(&dimension)));
        all.sort_by_key(|(d, _)| on.iter().position(|is| is == d).unwrap_or(on.len()));
        Levels(all)
    }

    /// Those that are on, the first one first.
    pub fn on(&self) -> Vec<Dimension> {
        self.0.iter().filter(|(_, on)| *on).map(|(dimension, _)| *dimension).collect()
    }

    /// Switch one on or off. It stays where it is.
    pub fn toggle(&mut self, dimension: Dimension) {
        for (is, on) in &mut self.0 {
            *on ^= *is == dimension;
        }
    }

    /// Put the one at `from` to where the one at `to` is, and those between them one further.
    pub fn put(&mut self, from: usize, to: usize) {
        if from >= self.0.len() || to >= self.0.len() {
            return;
        }
        match from < to {
            true => self.0[from..=to].rotate_left(1),
            false => self.0[to..=from].rotate_right(1),
        }
    }

    /// As they may be, whatever was read: each dimension once.
    fn checked(self, default: Levels) -> Levels {
        let has = |dimension| self.0.iter().any(|(is, _)| *is == dimension);
        if Dimension::ALL.into_iter().all(has) {
            self
        } else {
            default
        }
    }
}

/// By what something is done: by nothing, by one dimension, or by what the user puts together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum By {
    #[default]
    Nothing,
    One(Dimension),
    Custom,
}

impl By {
    /// Those there are to choose from, of which groups are one only where there are some.
    pub fn there(groups: bool) -> Vec<By> {
        let of = Dimension::there(groups).into_iter().map(By::One);
        std::iter::once(By::Nothing).chain(of).chain([By::Custom]).collect()
    }

    /// The dimensions that is, where `custom` is what the user put together.
    fn dimensions(self, custom: &Levels) -> Vec<Dimension> {
        match self {
            By::Nothing => Vec::new(),
            By::One(dimension) => vec![dimension],
            By::Custom => custom.on(),
        }
    }
}

/// How the channels are arranged: what the controls over the list set, and Options > Channel Browser
/// what they are set to at first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Arranged {
    /// The tab that is open: a list, or a tree by these.
    pub view: By,
    pub view_custom: Levels,
    pub sort: By,
    pub sort_custom: Levels,
    /// The chosen sort the other way round. Without one the channels stay as they are in the file.
    pub descending: bool,
    /// The dimension whose values are there to choose from.
    pub tabs: Option<Dimension>,
    pub color: Levels,
    /// What the row of a series says, as far as nothing above it does.
    pub label: Levels,
}

impl Default for Arranged {
    fn default() -> Arranged {
        Arranged {
            view: By::Nothing,
            view_custom: Levels([
                (Dimension::File, false),
                (Dimension::Group, false),
                (Dimension::Unit, true),
                (Dimension::Channel, true),
            ]),
            sort: By::Nothing,
            sort_custom: Levels::ALL,
            descending: false,
            tabs: None,
            color: Levels::NONE,
            label: Levels([
                (Dimension::Channel, true),
                (Dimension::File, true),
                (Dimension::Group, true),
                (Dimension::Unit, true),
            ]),
        }
    }
}

impl Arranged {
    /// What the tree is grouped by, from the top down. Nothing: it is a list.
    pub fn groups(&self) -> Vec<Dimension> {
        self.view.dimensions(&self.view_custom)
    }

    pub fn sorts(&self) -> Vec<Dimension> {
        self.sort.dimensions(&self.sort_custom)
    }

    /// What there is of it: without any `groups` nothing is arranged by them, whatever is set for when
    /// there are some.
    pub fn there(self, groups: bool) -> Arranged {
        if groups {
            return self;
        }
        let by = |by| if by == By::One(Dimension::Group) { By::Nothing } else { by };
        let levels = |levels: Levels| {
            Levels(levels.0.map(|(dimension, on)| (dimension, on && dimension != Dimension::Group)))
        };
        Arranged {
            view: by(self.view),
            view_custom: levels(self.view_custom),
            sort: by(self.sort),
            sort_custom: levels(self.sort_custom),
            descending: self.descending,
            tabs: self.tabs.filter(|tabs| *tabs != Dimension::Group),
            color: levels(self.color),
            label: levels(self.label),
        }
    }

    /// As it may be, whatever was read.
    pub fn checked(self) -> Arranged {
        let default = Arranged::default();
        Arranged {
            view_custom: self.view_custom.checked(default.view_custom),
            sort_custom: self.sort_custom.checked(default.sort_custom),
            color: self.color.checked(default.color),
            label: self.label.checked(default.label),
            ..self
        }
    }
}

/// The groups that a series is in in its file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupPath {
    /// All of them as one text, the outermost first. Of a series in none that, in words.
    pub text: String,
    /// Each with what it is called; nothing of a series in none.
    pub groups: Vec<(GroupId, String)>,
}

impl GroupPath {
    /// That of a series in no group, which is called `text`.
    pub fn none(text: &str) -> GroupPath {
        GroupPath { text: text.to_owned(), groups: Vec::new() }
    }

    /// Those of all groups of a file, each where its id says; nothing if it has none that matter.
    pub fn all_of(ds: &Dataset) -> Vec<GroupPath> {
        if !ds.is_hierarchical() {
            return Vec::new();
        }
        let path = |group: &tsmodel::Group| {
            let above = |id: &GroupId| ds.group(*id).and_then(|group| group.parent);
            let ways = std::iter::successors(Some(group.id), above).take(ds.groups.len());
            let mut groups: Vec<(GroupId, String)> =
                ways.filter_map(|id| Some((id, ds.group(id)?.name.clone()))).collect();
            groups.reverse();
            let names: Vec<&str> = groups.iter().map(|(_, name)| name.as_str()).collect();
            GroupPath { text: names.join(WITHIN), groups }
        };
        ds.groups.iter().map(path).collect()
    }
}

/// What a series is in the browser: its identity, and the values of the dimensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelRecord<'a> {
    pub key: SeriesKey,
    pub file_name: &'a str,
    /// The alias of the file, if it has one. Search by file looks at it when aliases are on.
    pub file_alias: Option<&'a str>,
    pub name: &'a str,
    pub alias: Option<&'a str>,
    pub comment: Option<&'a str>,
    pub group: &'a GroupPath,
    /// What its unit is called in the list, where one without a unit has a name too.
    pub unit: &'a str,
    pub unit_ucum: Option<&'a str>,
    /// Whether it can be plotted, and is not the time of others.
    pub is_channel: bool,
    /// Not so where it is listed for what was made from it, which is what a search found.
    pub matched: bool,
}

impl<'a> ChannelRecord<'a> {
    pub fn value(&self, dimension: Dimension) -> &'a str {
        match dimension {
            Dimension::File => self.file_name,
            Dimension::Group => &self.group.text,
            Dimension::Channel => self.name,
            Dimension::Unit => self.unit,
        }
    }

    /// Whether the search finds this record by the dimension `scope`, or with none by any of them.
    pub fn matches_query(
        &self,
        pattern: &Pattern,
        scope: Option<Dimension>,
        by_alias: bool,
    ) -> bool {
        let named = |alias, name| Name::found(pattern, alias, name, by_alias);
        let says = |text: Option<&str>| text.is_some_and(|text| pattern.matches(text));
        let by = |dimension| scope.is_none_or(|scope| scope == dimension);
        pattern.is_empty()
            || by(Dimension::Channel) && (named(self.alias, self.name) || says(self.comment))
            || by(Dimension::File) && named(self.file_alias, self.file_name)
            || by(Dimension::Group)
                && !self.group.groups.is_empty()
                && pattern.matches(&self.group.text)
            || by(Dimension::Unit) && (says(Some(self.unit)) || says(self.unit_ucum))
    }

    /// Whether what it is of each of them may be there.
    pub fn matches_values(&self, filter: &ValueFilter) -> bool {
        Dimension::ALL.into_iter().all(|d| filter.accepts(d, self.value(d)))
    }
}

/// Allow and hide values of a dimension, and hide or keep channel identities.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValueFilter {
    allow: HashMap<Dimension, HashSet<String>>,
    deny: HashMap<Dimension, HashSet<String>>,
    allow_ids: Option<HashSet<SeriesKey>>,
    deny_ids: HashSet<SeriesKey>,
}

/// It is hashed in every frame, and there can be many channels in it: whatever order they come in,
/// what is made of each is added up.
impl Hash for ValueFilter {
    fn hash<H: Hasher>(&self, state: &mut H) {
        fn all<T: Hash>(set: &HashSet<T>) -> (usize, u64) {
            (set.len(), set.iter().fold(0, |sum, one| sum.wrapping_add(list::hashed(one))))
        }
        for dimension in Dimension::ALL {
            [&self.allow, &self.deny].map(|of| of.get(&dimension).map(all)).hash(state);
        }
        (self.allow_ids.as_ref().map(all), all(&self.deny_ids)).hash(state);
    }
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

    /// What is allowed besides stays as it is: with the last of that hidden nothing is left, and not
    /// everything there again.
    pub fn hide(&mut self, dimension: Dimension, value: String) {
        self.deny.entry(dimension).or_default().insert(value);
    }

    pub fn clear(&mut self) {
        *self = ValueFilter::default();
    }

    /// The same of channels as [`ValueFilter::hide`] of values.
    pub fn hide_channels(&mut self, ids: &[SeriesKey]) {
        self.deny_ids.extend(ids);
    }

    pub fn allow_only_channels(&mut self, ids: &[SeriesKey]) {
        for id in ids {
            self.deny_ids.remove(id);
        }
        self.allow_ids = Some(ids.iter().copied().collect());
    }

    /// Whether it is one of those that are hidden.
    pub fn hides(&self, key: SeriesKey) -> bool {
        self.deny_ids.contains(&key)
    }

    /// The channels of these files are gone. Where none of the allowed ones is left, all others are
    /// there again.
    pub fn forget(&mut self, files: &HashSet<FileId>) {
        self.deny_ids.retain(|key| !files.contains(&key.file));
        if let Some(allow) = &mut self.allow_ids {
            allow.retain(|key| !files.contains(&key.file));
        }
        self.allow_ids = self.allow_ids.take().filter(|allow| !allow.is_empty());
    }

    pub fn accepts_channel(&self, key: SeriesKey) -> bool {
        self.allow_ids.as_ref().is_none_or(|allow| allow.contains(&key)) && !self.hides(key)
    }

    pub fn accepts(&self, dimension: Dimension, value: &str) -> bool {
        self.allow.get(&dimension).is_none_or(|allow| allow.contains(value))
            && !self.deny.get(&dimension).is_some_and(|deny| deny.contains(value))
    }

    pub fn is_empty(&self) -> bool {
        self.allow.is_empty()
            && self.deny.is_empty()
            && self.allow_ids.is_none()
            && self.deny_ids.is_empty()
    }

    pub fn chips(&self) -> Vec<FilterChipKind> {
        let mut chips = Vec::new();
        for dimension in Dimension::ALL {
            for (of, hide) in [(&self.allow, false), (&self.deny, true)] {
                let mut values: Vec<_> = of.get(&dimension).into_iter().flatten().collect();
                values.sort_by_cached_key(|value| value.to_lowercase());
                let chip = |value: &String| FilterChipKind::Dimension {
                    dimension,
                    value: value.clone(),
                    hide,
                };
                chips.extend(values.into_iter().map(chip));
            }
        }
        if let Some(allow) = &self.allow_ids {
            chips.push(FilterChipKind::Channels { exclusive: true, count: allow.len() });
        }
        if !self.deny_ids.is_empty() {
            chips.push(FilterChipKind::Channels { exclusive: false, count: self.deny_ids.len() });
        }
        chips
    }

    pub fn remove_chip(&mut self, kind: &FilterChipKind) {
        match kind {
            FilterChipKind::Dimension { dimension, value, hide } => {
                let of = if *hide { &mut self.deny } else { &mut self.allow };
                if let Some(values) = of.get_mut(dimension) {
                    values.remove(value);
                    if values.is_empty() {
                        of.remove(dimension);
                    }
                }
            }
            FilterChipKind::Channels { exclusive: true, .. } => self.allow_ids = None,
            FilterChipKind::Channels { exclusive: false, .. } => self.deny_ids.clear(),
        }
    }
}

/// One of the filters that are on, as it is shown over the list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FilterChipKind {
    Dimension { dimension: Dimension, value: String, hide: bool },
    Channels { exclusive: bool, count: usize },
}

/// How the browser looks at the open files.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ViewSpec {
    pub by: Arranged,
    /// Of the values of [`Arranged::tabs`] those that are open; none of them, all.
    pub tab_selection: Vec<String>,
    /// What the search looks at; none, all of them.
    pub search: Option<Dimension>,
    pub filter: ValueFilter,
    /// Whether a file that is open has groups. Without them nothing is arranged by any.
    pub has_groups: bool,
}

impl Default for ViewSpec {
    fn default() -> Self {
        Self {
            by: Arranged::default(),
            tab_selection: Vec::new(),
            search: Some(Dimension::Channel),
            filter: ValueFilter::default(),
            has_groups: false,
        }
    }
}

impl ViewSpec {
    /// How it is arranged, of what there is.
    pub fn arranged(&self) -> Arranged {
        self.by.there(self.has_groups)
    }

    /// What the search looks at, of what there is.
    pub fn scope(&self) -> Option<Dimension> {
        match self.search {
            Some(Dimension::Group) if !self.has_groups => Some(Dimension::Channel),
            scope => scope,
        }
    }

    /// The values that are open, of what there are tabs of.
    pub fn open_tabs(&self) -> Option<(Dimension, &[String])> {
        let tabs = self.arranged().tabs?;
        Some((tabs, &*self.tab_selection)).filter(|(_, open)| !open.is_empty())
    }

    /// What is listed under the tab `view`.
    pub fn open(&mut self, view: By) {
        self.by.view = view;
    }

    /// Have all of it arranged like this.
    pub fn arrange(&mut self, by: Arranged) {
        if by.tabs != self.by.tabs {
            // Those are values of something else.
            self.tab_selection.clear();
        }
        self.by = by;
    }

    /// What is listed is put into groups of these, from the top down.
    pub fn group_by(&mut self, dimensions: &[Dimension]) {
        self.by.view = match *dimensions {
            [] => By::Nothing,
            [one] => By::One(one),
            _ => By::Custom,
        };
        if self.by.view == By::Custom {
            self.by.view_custom = Levels::of(dimensions);
        }
    }

    /// Whether there are groups, which open and close.
    pub fn is_tree(&self) -> bool {
        !self.arranged().groups().is_empty()
    }

    pub fn click_tab(&mut self, value: &str, toggle: bool) {
        if toggle {
            match self.tab_selection.iter().position(|item| item == value) {
                Some(index) => _ = self.tab_selection.remove(index),
                None => self.tab_selection.push(value.to_owned()),
            }
        } else if self.tab_selection == [value] {
            self.tab_selection.clear();
        } else {
            self.tab_selection = vec![value.to_owned()];
        }
    }

    pub fn accepts_tab(&self, record: &ChannelRecord<'_>) -> bool {
        self.open_tabs().is_none_or(|(dimension, open)| {
            let value = record.value(dimension);
            open.iter().any(|item| item == value)
        })
    }
}

/// What the color of a channel is of: its values of these dimensions.
pub fn color_key(dimensions: &[Dimension], value: impl Fn(Dimension) -> String) -> String {
    dimensions.iter().map(|d| value(*d)).collect::<Vec<_>>().join(" / ")
}

/// Twenty colors, of Carbon's categorical palette and its neighbours, for labels.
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

/// The values there are of a dimension, as a person looks for them: whatever their case.
pub fn tab_values(records: &[ChannelRecord<'_>], dimension: Dimension) -> Vec<String> {
    let values: BTreeSet<&str> = records.iter().map(|record| record.value(dimension)).collect();
    let mut values: Vec<&str> = values.into_iter().collect();
    values.sort_by_cached_key(|value| value.to_lowercase());
    values.into_iter().map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsmodel::SeriesId;

    static IN_NONE: GroupPath = GroupPath { text: String::new(), groups: Vec::new() };

    fn key(file: FileId, series: u32) -> SeriesKey {
        SeriesKey { file, series: SeriesId(series) }
    }

    fn record(
        file: &'static str,
        name: &'static str,
        unit: &'static str,
    ) -> ChannelRecord<'static> {
        ChannelRecord {
            key: key(1, 0),
            file_name: file,
            file_alias: None,
            name,
            alias: None,
            comment: None,
            group: &IN_NONE,
            unit,
            unit_ucum: None,
            is_channel: true,
            matched: true,
        }
    }

    #[test]
    fn wildcards_respect_scope() {
        let item = record("lauf_a.rsp", "VehicleSpeed", "km/h");
        let found =
            |text: &str, scope| item.matches_query(&Pattern::new(text, false), scope, false);
        let by = |dimension| Some(dimension);
        assert!(found("speed", by(Dimension::Channel)));
        assert!(!found("lauf", by(Dimension::Channel)));
        assert!(found("lauf", by(Dimension::File)));
        assert!(found("km*", by(Dimension::Unit)));
        assert!(found("veh*speed", by(Dimension::Channel)));
        assert!(["lauf", "km*", "speed"].into_iter().all(|text| found(text, None)));
        assert!(!found("torque", None));
    }

    #[test]
    fn a_search_finds_the_alias_when_aliases_are_on() {
        let mut item = record("lauf_a.rsp", "VehicleSpeed", "km/h");
        (item.file_alias, item.alias) = (Some("Monday"), Some("v"));
        let found = |text: &str, scope, by_alias| {
            item.matches_query(&Pattern::new(text, false), Some(scope), by_alias)
        };
        assert!(found("monday", Dimension::File, true));
        assert!(!found("monday", Dimension::File, false));
        assert!(found("lauf", Dimension::File, false));
        // The words of it may be in the alias and in the name.
        assert!(found("\"v \" vehicle", Dimension::Channel, true));
        assert!(!found("\"v \" vehicle", Dimension::Channel, false));
    }

    #[test]
    fn click_tab_selects_one_or_toggles() {
        let mut spec = ViewSpec::default();
        spec.click_tab("N", false);
        assert_eq!(spec.tab_selection, ["N"]);
        spec.click_tab("Nm", true);
        assert_eq!(spec.tab_selection, ["N", "Nm"]);
        spec.click_tab("N", true);
        assert_eq!(spec.tab_selection, ["Nm"]);
        spec.click_tab("Nm", true);
        assert!(spec.tab_selection.is_empty());
        spec.click_tab("N", false);
        spec.click_tab("N", false);
        assert!(spec.tab_selection.is_empty());
    }

    #[test]
    fn palette_has_twenty_colors() {
        assert_eq!(COLOR_PALETTE.len(), 20);
        let unique: HashSet<u32> = COLOR_PALETTE.into_iter().collect();
        assert_eq!(unique.len(), 20);
        assert_ne!(color_index("lauf_a.rsp"), color_index("lauf_b.mf4"));
        assert_eq!(ink_on(0x002d9c), 0xffffff);
        assert_eq!(ink_on(0x6fdc8c), 0x161616);
    }

    #[test]
    fn channel_identity_filter_hides_and_keeps() {
        let mut filter = ValueFilter::default();
        let (fx, fy, same_name) = (key(1, 0), key(1, 1), key(2, 0));
        filter.hide_channels(&[fx]);
        assert!(!filter.accepts_channel(fx));
        assert!(filter.accepts_channel(fy) && filter.accepts_channel(same_name));
        filter.allow_only_channels(&[fy, same_name]);
        assert!(!filter.accepts_channel(fx) && filter.accepts_channel(fy));
        assert!(filter.chips().contains(&FilterChipKind::Channels { exclusive: true, count: 2 }));
        filter.clear();
        assert!(filter.accepts_channel(fx));
    }

    /// Hiding the last of what is shown alone once had everything else there again.
    #[test]
    fn with_the_last_allowed_one_hidden_nothing_is_left() {
        let mut filter = ValueFilter::default();
        filter.allow_only_channels(&[key(1, 0)]);
        filter.hide_channels(&[key(1, 0)]);
        assert!(!filter.accepts_channel(key(1, 0)) && !filter.accepts_channel(key(1, 1)));
        filter.clear();
        filter.allow_only(Dimension::Unit, "N".to_owned());
        filter.hide(Dimension::Unit, "N".to_owned());
        assert!(!filter.accepts(Dimension::Unit, "N") && !filter.accepts(Dimension::Unit, "Nm"));
        // Each has a tag of its own, and is taken off by that.
        let chips = filter.chips();
        assert_eq!(chips.len(), 2);
        filter.remove_chip(&chips[1]);
        assert!(filter.accepts(Dimension::Unit, "N") && !filter.accepts(Dimension::Unit, "Nm"));
    }

    #[test]
    fn the_channels_of_a_closed_file_are_no_filter_any_more() {
        let mut filter = ValueFilter::default();
        filter.allow_only_channels(&[key(1, 0), key(2, 0)]);
        filter.hide_channels(&[key(1, 3)]);
        filter.forget(&HashSet::from([1]));
        assert!(filter.accepts_channel(key(2, 0)) && !filter.accepts_channel(key(2, 1)));
        filter.forget(&HashSet::from([2]));
        assert!(filter.is_empty() && filter.accepts_channel(key(3, 1)));
    }

    #[test]
    fn taking_the_last_chip_leaves_the_filter_empty() {
        let mut filter = ValueFilter::default();
        filter.allow_only(Dimension::Channel, "time".to_owned());
        assert!(!filter.is_empty());
        let chips = filter.chips();
        filter.remove_chip(&chips[0]);
        assert!(filter.is_empty() && filter.chips().is_empty());
        assert!(filter.accepts(Dimension::Channel, "value"));
    }

    #[test]
    fn levels_are_switched_and_put_elsewhere() {
        use Dimension::{Channel, File, Group, Unit};
        let mut levels = Levels::NONE;
        assert!(levels.on().is_empty());
        levels.toggle(Channel);
        levels.toggle(File);
        assert_eq!(levels.on(), [File, Channel]);
        // To the front, and from there to the end.
        levels.put(3, 0);
        assert_eq!(levels.on(), [Channel, File]);
        assert_eq!(levels.0.map(|(d, _)| d), [Channel, File, Group, Unit]);
        levels.put(0, 3);
        assert_eq!(levels.0.map(|(d, _)| d), Dimension::ALL);
        levels.toggle(Unit);
        levels.toggle(Group);
        assert_eq!(levels.on(), Dimension::ALL);
        levels.put(1, 7);
        assert_eq!(levels, Levels::ALL);
        assert_eq!(Levels::of(&[Unit, File]).on(), [Unit, File]);
        assert_eq!(Levels::of(&[Unit, File]).0[2..], [(Group, false), (Channel, false)]);
    }

    #[test]
    fn what_was_read_has_each_dimension_once() {
        let twice = Levels([(Dimension::File, true); 4]);
        let read =
            Arranged { view_custom: twice, color: twice, label: twice, ..Arranged::default() };
        assert_eq!(read.checked(), Arranged::default());
        let fine = Arranged { color: Levels::of(&[Dimension::Unit]), ..Arranged::default() };
        assert_eq!(fine.checked(), fine);
    }

    /// What is set by groups is so only as long as there are some, and is not forgotten meanwhile.
    #[test]
    fn without_groups_nothing_is_by_them() {
        use Dimension::{Channel, File, Group, Unit};
        let mut spec = ViewSpec { search: Some(Group), ..ViewSpec::default() };
        spec.by = Arranged {
            view: By::One(Group),
            view_custom: Levels::of(&[Group, Unit]),
            sort: By::Custom,
            sort_custom: Levels::ALL,
            descending: true,
            tabs: Some(Group),
            color: Levels::of(&[Group]),
            label: Levels::of(&[Group, Channel]),
        };
        spec.tab_selection = vec!["run".into()];
        let by = spec.arranged();
        assert_eq!((by.view, by.sorts()), (By::Nothing, vec![File, Unit, Channel]));
        assert_eq!((by.tabs, by.color.on(), by.descending), (None, vec![], true));
        assert_eq!(by.label.on(), [Channel]);
        assert_eq!((spec.scope(), spec.open_tabs()), (Some(Channel), None));
        assert!(!spec.is_tree() && spec.accepts_tab(&record("a.rsp", "v", "km/h")));
        spec.by.view = By::Custom;
        assert_eq!(spec.arranged().groups(), [Unit]);

        spec.has_groups = true;
        assert_eq!((spec.arranged(), spec.scope()), (spec.by, Some(Group)));
        assert_eq!(spec.arranged().groups(), [Group, Unit]);
        assert!(!spec.accepts_tab(&record("a.rsp", "v", "km/h")));
        assert_eq!(By::there(true).len(), By::there(false).len() + 1);
    }

    #[test]
    fn a_tab_is_a_list_or_a_tree_by_its_dimensions() {
        use Dimension::{Channel, File, Unit};
        let mut spec = ViewSpec { has_groups: true, ..ViewSpec::default() };
        assert!(!spec.is_tree(), "the list is there first");
        for dimension in Dimension::ALL {
            spec.open(By::One(dimension));
            assert_eq!(spec.by.groups(), [dimension]);
        }
        spec.open(By::Custom);
        assert_eq!(spec.by.groups(), [Unit, Channel]);
        spec.group_by(&[Unit, File]);
        assert_eq!((spec.by.view, spec.by.groups()), (By::Custom, vec![Unit, File]));
        // Without any it is the list.
        spec.by.view_custom = Levels::NONE;
        assert!(!spec.is_tree());
        spec.group_by(&[File]);
        assert_eq!(spec.by.view, By::One(File));
    }
}
