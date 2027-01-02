//! What is listed, in its order: a plain list, or groups with what is in them.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use tsmodel::GroupId;

use super::label::Label;
use super::{Arranged, ChannelRecord, Dimension};
use crate::files::{FileId, SeriesKey};
use crate::names::WITHIN;

/// What a group is known by, for opening and closing it: what it is of, and the groups it is in. Two
/// files can have the same unit.
pub type GroupKey = u64;

/// The same number for the same thing in every frame.
pub fn hashed(one: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    one.hash(&mut hasher);
    hasher.finish()
}

/// What groups are made by: of files each is one of its own, whatever it is called.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Value<'a> {
    File(FileId),
    Text(&'a str),
    /// In no group of a file, and not in one that is called so.
    Nothing,
}

fn group_key(above: GroupKey, dimension: Dimension, value: Value<'_>) -> GroupKey {
    hashed((above, dimension, value))
}

/// What the group of a file at the top of the tree is known by.
pub fn file_root(file: FileId) -> GroupKey {
    group_key(0, Dimension::File, Value::File(file))
}

/// One of the groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub id: GroupKey,
    pub dimension: Dimension,
    pub name: String,
    /// Of a group of a file all it is in and itself, as [`ChannelRecord::value`] has it; the others
    /// are told by their name.
    pub path: Option<String>,
    /// The file it is, if it is one.
    pub file: Option<FileId>,
    /// The group of a file it is, where it is that of one file alone.
    pub own: Option<(FileId, GroupId)>,
    /// How many series are in it, and in the groups in it.
    pub count: usize,
    pub below: Branch,
}

/// What is in a group, or at the top: series, and after those the groups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branch {
    series: Vec<SeriesKey>,
    groups: Vec<Group>,
}

impl Branch {
    /// The series that are in none of the groups in it.
    pub fn series(&self) -> &[SeriesKey] {
        &self.series
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// The group known by `id`, if it is anywhere in this.
    pub fn find(&self, id: GroupKey) -> Option<&Group> {
        let groups = self.groups();
        groups.iter().find(|g| g.id == id).or_else(|| groups.iter().find_map(|g| g.below.find(id)))
    }

    /// All groups there are in this.
    pub fn ids(&self, into: &mut HashSet<GroupKey>) {
        for group in self.groups() {
            into.insert(group.id);
            group.below.ids(into);
        }
    }

    /// The series in it, in their order.
    pub fn keys(&self) -> Vec<SeriesKey> {
        let below = self.groups.iter().flat_map(|group| group.below.keys());
        self.series.iter().copied().chain(below).collect()
    }
}

/// Where each of these is once they are sorted as a person does, whatever their case.
fn ranks<'a>(values: impl Iterator<Item = &'a str>) -> HashMap<&'a str, usize> {
    let values: HashSet<&str> = values.collect();
    let mut values: Vec<&str> = values.into_iter().collect();
    values.sort_by_cached_key(|value| (value.to_lowercase(), *value));
    values.into_iter().zip(0..).collect()
}

/// Sort what is there file by file, each as it is in there. What is the same by all of the dimensions
/// stays like that.
pub fn sort(records: &mut [ChannelRecord<'_>], by: &Arranged) {
    let dimensions = by.sorts();
    if dimensions.is_empty() {
        return;
    }
    let of = |d: &Dimension| (*d, ranks(records.iter().map(|record| record.value(*d))));
    let ranks: Vec<_> = dimensions.iter().map(of).collect();
    records.sort_by_cached_key(|record| {
        let mut key = [0; Dimension::ALL.len()];
        for (place, (dimension, ranks)) in key.iter_mut().zip(&ranks) {
            *place = ranks.get(record.value(*dimension)).copied().unwrap_or_default();
        }
        key
    });
    if by.descending {
        records.reverse();
    }
}

/// Whether the tree is of files with the groups that each has itself in it, as the file has them.
pub fn of_own_groups(groups: &[Dimension]) -> bool {
    use Dimension::{Channel, File, Group};
    matches!(groups, [File, Group] | [File, Group, Channel])
}

/// What of the `groups` is one in the tree.
fn levels(groups: &[Dimension]) -> &[Dimension] {
    use Dimension::{Channel, File};
    match groups {
        // The groups of a file are those it has itself, which are not made here.
        _ if of_own_groups(groups) => &groups[..1],
        // In a group a channel is there itself, and not in one of its name; and in one of its name the
        // files it is in are.
        [above @ .., Channel] if !above.is_empty() => above,
        [above @ .., File] if above.last() == Some(&Channel) => above,
        _ => groups,
    }
}

/// What a series is in, from the outermost on: what of the tree is made here and, where those are
/// `nested`, the groups of its file.
pub fn above(by: &Arranged, nested: bool) -> Vec<Dimension> {
    let groups = by.groups();
    let own = (nested && !levels(&groups).contains(&Dimension::Group)).then_some(Dimension::Group);
    levels(&groups).iter().copied().chain(own).collect()
}

/// What the row of a series says, of what is set for that: nothing that it is in, be that made here or,
/// where those are `nested`, the groups of its file; and not its file where there are no others of these
/// `files`.
pub fn label(by: &Arranged, files: usize, nested: bool) -> Label {
    use Dimension::{Channel, File};
    let (groups, above) = (by.groups(), above(by, nested));
    // What is in the tree as these rows and not as groups.
    let rows = &groups[levels(&groups).len()..];
    let itself = rows.iter().copied().find(|d| matches!(d, Channel | File));
    let says =
        |d: &Dimension| itself == Some(*d) || !above.contains(d) && (*d != File || files > 1);
    let mut parts: Vec<Dimension> = by.label.on().into_iter().filter(says).collect();
    if let Some(itself) = itself.filter(|itself| !parts.contains(itself)) {
        parts.insert(0, itself);
    }
    Label::of(&parts)
}

/// The `records` as they are arranged. They are of these `files`, by what those are called: at the top of
/// a tree each of them is there, whether a search finds something in it or not.
pub fn arranged<'a>(
    records: &[ChannelRecord<'a>],
    by: &Arranged,
    files: &[(FileId, &'a str)],
) -> Branch {
    let (groups, sorts) = (by.groups(), by.sorts());
    // Groups are sorted by what they are called. Files are as they were opened, and their groups as
    // they have them, unless they are what is sorted by.
    let level = |&dimension: &Dimension| {
        let sorted = sorts.contains(&dimension);
        let ranks = match dimension {
            Dimension::Group => HashMap::new(),
            Dimension::File if !sorted => HashMap::new(),
            Dimension::File => ranks(files.iter().map(|(_, name)| *name)),
            _ => ranks(records.iter().map(|record| record.value(dimension))),
        };
        Level { dimension, ranks, sorted, turned: sorted && by.descending }
    };
    let levels: Vec<Level<'_>> = levels(&groups).iter().map(level).collect();
    let at_top = match levels.first() {
        Some(level) if level.dimension == Dimension::File => files,
        _ => &[],
    };
    branch(records.iter().collect(), &levels, 0, at_top)
}

/// A level of groups.
struct Level<'a> {
    dimension: Dimension,
    /// Where each of its values is among the others; nothing for files that are as they were opened.
    ranks: HashMap<&'a str, usize>,
    /// Whether it is among what is sorted by, and that the other way round.
    sorted: bool,
    turned: bool,
}

/// What is under the group `above`; the files `there` are groups in it even with nothing in them.
fn branch<'a>(
    records: Vec<&ChannelRecord<'a>>,
    levels: &[Level<'a>],
    above: GroupKey,
    there: &[(FileId, &'a str)],
) -> Branch {
    let Some((level, below)) = levels.split_first() else {
        let series = records.into_iter().map(|record| record.key).collect();
        return Branch { series, groups: Vec::new() };
    };
    let dimension = level.dimension;
    if dimension == Dimension::Group {
        return Branch { series: Vec::new(), groups: groups_of_files(records, levels, above) };
    }
    type Of<'r, 'a> = (Value<'a>, &'a str, Vec<&'r ChannelRecord<'a>>);
    let mut groups: Vec<Of<'_, 'a>> =
        there.iter().map(|(file, name)| (Value::File(*file), *name, Vec::new())).collect();
    let mut places: HashMap<Value<'a>, usize> =
        groups.iter().zip(0..).map(|((value, ..), at)| (*value, at)).collect();
    for record in records {
        let name = record.value(dimension);
        let value = match dimension {
            Dimension::File => Value::File(record.key.file),
            Dimension::Group | Dimension::Unit | Dimension::Channel => Value::Text(name),
        };
        let at = *places.entry(value).or_insert_with(|| {
            groups.push((value, name, Vec::new()));
            groups.len() - 1
        });
        groups[at].2.push(record);
    }
    groups.sort_by_key(|(value, name, _)| {
        let file = match value {
            Value::File(file) => Some(*file),
            Value::Text(_) | Value::Nothing => None,
        };
        (level.ranks.get(name).copied(), file)
    });
    if level.turned {
        groups.reverse();
    }
    let made = groups.into_iter().map(|(value, name, of)| {
        let id = group_key(above, dimension, value);
        let file = match value {
            Value::File(file) => Some(file),
            Value::Text(_) | Value::Nothing => None,
        };
        let (name, count) = (name.to_owned(), of.len());
        let below = branch(of, below, id, &[]);
        Group { id, dimension, name, path: None, file, own: None, count, below }
    });
    Branch { series: Vec::new(), groups: made.collect() }
}

/// The groups that files have themselves, each in the one it is in there: what has the same name in
/// two files is one. Before them, what is in none.
fn groups_of_files<'a>(
    records: Vec<&ChannelRecord<'a>>,
    levels: &[Level<'a>],
    above: GroupKey,
) -> Vec<Group> {
    type Records<'r, 'a> = Vec<&'r ChannelRecord<'a>>;
    let (none, some): (Records<'_, 'a>, Records<'_, 'a>) =
        records.into_iter().partition(|record| record.group.groups.is_empty());
    let none = none.first().map(|first| first.group.text.clone()).zip(Some(none));
    let none = none.map(|(name, of)| {
        let id = group_key(above, Dimension::Group, Value::Nothing);
        let (path, count) = (Some(name.clone()), of.len());
        let below = branch(of, &levels[1..], id, &[]);
        Group { id, dimension: Dimension::Group, name, path, file: None, own: None, count, below }
    });
    none.into_iter().chain(groups_within(some, levels, above, 0)).collect()
}

/// Those at `depth` of what is in the same group above that.
fn groups_within<'a>(
    records: Vec<&ChannelRecord<'a>>,
    levels: &[Level<'a>],
    above: GroupKey,
    depth: usize,
) -> Vec<Group> {
    let level = &levels[0];
    let mut names: Vec<(&str, Vec<&ChannelRecord<'a>>)> = Vec::new();
    let mut places: HashMap<&str, usize> = HashMap::new();
    for record in records {
        let name = record.group.groups[depth].1.as_str();
        let at = *places.entry(name).or_insert_with(|| {
            names.push((name, Vec::new()));
            names.len() - 1
        });
        names[at].1.push(record);
    }
    let own = |record: &&ChannelRecord<'_>| (record.key.file, record.group.groups[depth].0);
    // As the first file has them that has them.
    names.sort_by_cached_key(|(name, of)| {
        let name = level.sorted.then(|| (name.to_lowercase(), *name));
        (name, of.iter().map(own).min())
    });
    if level.turned {
        names.reverse();
    }
    let made = names.into_iter().map(|(name, of)| {
        let id = group_key(above, Dimension::Group, Value::Text(name));
        let (first, count) = (own(&of[0]), of.len());
        let alone = of.iter().all(|record| own(record) == first);
        let way = of[0].group.groups[..=depth].iter().map(|(_, name)| name.as_str());
        let path = way.collect::<Vec<_>>().join(WITHIN);
        let (here, deeper): (Vec<_>, Vec<_>) =
            of.into_iter().partition(|record| record.group.groups.len() == depth + 1);
        let mut below = branch(here, &levels[1..], id, &[]);
        below.groups.extend(groups_within(deeper, levels, id, depth + 1));
        Group {
            id,
            dimension: Dimension::Group,
            name: name.to_owned(),
            path: Some(path),
            file: None,
            own: alone.then_some(first),
            count,
            below,
        }
    });
    made.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::{tab_values, By, GroupPath, Levels, ViewSpec};
    use crate::search::Pattern;
    use tsmodel::SeriesId;

    use Dimension::{Channel, File, Unit};

    static IN_NONE: GroupPath = GroupPath { text: String::new(), groups: Vec::new() };

    fn rec(
        file: FileId,
        series: u32,
        file_name: &'static str,
        name: &'static str,
        unit: &'static str,
    ) -> ChannelRecord<'static> {
        ChannelRecord {
            key: SeriesKey { file, series: SeriesId(series) },
            file_name,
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

    const FILES: [(FileId, &str); 2] = [(1, "lauf_b.rsp"), (2, "lauf_a.mf4")];

    fn two_files() -> Vec<ChannelRecord<'static>> {
        vec![
            rec(1, 0, "lauf_b.rsp", "FX", "N"),
            rec(1, 1, "lauf_b.rsp", "fy", "N"),
            rec(2, 0, "lauf_a.mf4", "FX", "kN"),
            rec(2, 1, "lauf_a.mf4", "MZ", "Nm"),
        ]
    }

    /// What is listed with everything open, each a dot further in than what it is in.
    fn outline(spec: &ViewSpec, query: &str) -> Vec<String> {
        let (pattern, all) = (Pattern::new(query, false), two_files());
        let found = |r: &&ChannelRecord| {
            r.matches_query(&pattern, spec.search, false)
                && r.matches_values(&spec.filter)
                && spec.accepts_tab(r)
        };
        let mut records: Vec<_> = all.iter().filter(found).copied().collect();
        sort(&mut records, &spec.by);
        let branch = arranged(&records, &spec.by, &FILES);
        let label = label(&spec.by, FILES.len(), false);
        fn lines(branch: &Branch, label: Label, depth: usize, out: &mut Vec<String>) {
            let all = two_files();
            let dots = ".".repeat(depth);
            for group in branch.groups() {
                out.push(format!("{dots}{} {}", group.name, group.count));
                lines(&group.below, label, depth + 1, out);
            }
            for key in branch.series() {
                let r = all.iter().find(|r| r.key == *key).unwrap();
                let says = label.said(|part| part != Dimension::Group);
                let says = says.into_iter().filter(|part| *part != Unit).map(|part| r.value(part));
                out.push(format!("{dots}{}", says.collect::<Vec<_>>().join(" · ")));
            }
        }
        let mut out = Vec::new();
        lines(&branch, label, 0, &mut out);
        out
    }

    fn by(groups: &[Dimension]) -> ViewSpec {
        let mut spec = ViewSpec::default();
        spec.group_by(groups);
        spec
    }

    #[test]
    fn a_list_says_the_file_where_there_are_several() {
        let mut spec = ViewSpec::default();
        let all = ["FX · lauf_b.rsp", "fy · lauf_b.rsp", "FX · lauf_a.mf4", "MZ · lauf_a.mf4"];
        assert_eq!(outline(&spec, ""), all);
        assert_eq!(outline(&spec, "f?"), all[..3]);
        // Of one file there is nothing to say.
        assert!(!label(&spec.by, 1, false).has(File));
        assert!(label(&spec.by, 2, false).has(File));
        // The search is for names, unless it is for something else.
        assert!(outline(&spec, "lauf_a").is_empty());
        spec.search = Some(File);
        assert_eq!(outline(&spec, "lauf_a"), all[2..]);
    }

    #[test]
    fn each_dimension_makes_groups() {
        let files = ["lauf_b.rsp 2", ".FX", ".fy", "lauf_a.mf4 2", ".FX", ".MZ"];
        assert_eq!(outline(&by(&[File]), ""), files, "the files are as they were opened");
        let units =
            ["kN 1", ".FX · lauf_a.mf4", "N 2", ".FX · lauf_b.rsp", ".fy · lauf_b.rsp", "Nm 1"];
        assert_eq!(outline(&by(&[Unit]), "")[..6], units);
        // In a group a channel is there itself.
        assert_eq!(outline(&by(&[Unit, Channel]), "")[..6], units);
        // Under the name of a channel the files it is in are what is left to say.
        let channels = ["FX 2", ".lauf_b.rsp", ".lauf_a.mf4"];
        assert_eq!(outline(&by(&[Channel]), "fx"), channels);
        let units = ["FX 2", ".kN 1", "..lauf_a.mf4", ".N 1", "..lauf_b.rsp"];
        assert_eq!(outline(&by(&[Channel, Unit]), "fx"), units);
        assert_eq!(
            outline(&by(&[File, Unit]), "fx"),
            ["lauf_b.rsp 1", ".N 1", "..FX", "lauf_a.mf4 1", ".kN 1", "..FX"]
        );
    }

    /// What is clear from where a series is in the tree is not in its row, and all else is, in the order
    /// that is set.
    #[test]
    fn a_row_says_what_nothing_above_it_does() {
        use Dimension::Group;
        let says = |groups: &[Dimension], order: Levels, files: usize, nested: bool| {
            let by = Arranged { label: order, ..by(groups).by };
            label(&by, files, nested).parts().collect::<Vec<_>>()
        };
        let usual = Arranged::default().label;
        assert_eq!(says(&[], usual, 2, false), [Channel, File, Group, Unit]);
        assert_eq!(says(&[], usual, 1, false), [Channel, Group, Unit]);
        assert_eq!(says(&[Unit], usual, 2, false), [Channel, File, Group]);
        assert_eq!(says(&[Group], usual, 2, false), [Channel, File, Unit]);
        assert_eq!(says(&[Group, Unit], usual, 2, false), [Channel, File]);
        assert_eq!(says(&[Channel], usual, 2, false), [File, Group, Unit]);
        assert_eq!(says(&[Unit, Channel], usual, 2, false), [Channel, File, Group]);
        // The groups of a file are in the tree with it, unless they are not shown there.
        assert_eq!(says(&[File], usual, 2, true), [Channel, Unit]);
        assert_eq!(says(&[File], usual, 2, false), [Channel, Group, Unit]);
        assert_eq!(says(&[File, Group], usual, 2, true), [Channel, Unit]);
        assert_eq!(says(&[File, Group, Channel], usual, 2, true), [Channel, Unit]);
        // In the order that is set, without what is switched off there; but for what the rows are of.
        let order = Levels::of(&[Unit, Group, Channel]);
        assert_eq!(says(&[], order, 2, false), [Unit, Group, Channel]);
        assert_eq!(says(&[Unit], order, 2, false), [Group, Channel]);
        assert_eq!(says(&[Channel, File], order, 2, false), [File, Unit, Group]);
        assert_eq!(says(&[Unit, Channel], Levels::NONE, 2, false), [Channel]);
        assert_eq!(says(&[], Levels::NONE, 2, false), []);
    }

    #[test]
    fn a_file_with_nothing_found_in_it_keeps_its_place() {
        assert_eq!(outline(&by(&[File]), "mz"), ["lauf_b.rsp 0", "lauf_a.mf4 1", ".MZ"]);
        let mut spec = by(&[File]);
        spec.by.sort = By::One(File);
        assert_eq!(outline(&spec, "fy"), ["lauf_a.mf4 0", "lauf_b.rsp 1", ".fy"]);
        assert_eq!(outline(&by(&[Unit]), "fy"), ["N 1", ".fy · lauf_b.rsp"]);
    }

    /// Under the name of a channel the files it is in are what is left to say.
    #[test]
    fn files_under_a_channel_are_its_series() {
        assert_eq!(outline(&by(&[Channel, File]), "fx"), ["FX 2", ".lauf_b.rsp", ".lauf_a.mf4"]);
        let all = ["kN 1", ".FX 1", "..lauf_a.mf4", "N 1", ".FX 1", "..lauf_b.rsp"];
        assert_eq!(outline(&by(&[Unit, Channel, File]), "fx"), all);
    }

    #[test]
    fn groups_and_what_is_in_them_are_sorted() {
        let mut spec = by(&[File]);
        spec.by.sort = By::One(Channel);
        let files = ["lauf_b.rsp 2", ".FX", ".fy", "lauf_a.mf4 2", ".FX", ".MZ"];
        assert_eq!(outline(&spec, ""), files);
        spec.by.descending = true;
        let turned = ["lauf_b.rsp 2", ".fy", ".FX", "lauf_a.mf4 2", ".MZ", ".FX"];
        assert_eq!(outline(&spec, ""), turned, "the files were not what is sorted");
        spec.by.sort = By::One(File);
        assert_eq!(outline(&spec, "fx"), ["lauf_b.rsp 1", ".FX", "lauf_a.mf4 1", ".FX"]);
        spec.by.descending = false;
        assert_eq!(outline(&spec, "fx"), ["lauf_a.mf4 1", ".FX", "lauf_b.rsp 1", ".FX"]);

        // By more than one of them, in the order they are in.
        let mut spec = ViewSpec::default();
        (spec.by.sort, spec.by.sort_custom) = (By::Custom, Levels::of(&[Channel, File]));
        let sorted = ["FX · lauf_a.mf4", "FX · lauf_b.rsp", "fy · lauf_b.rsp", "MZ · lauf_a.mf4"];
        assert_eq!(outline(&spec, ""), sorted);
        spec.by.sort_custom = Levels::of(&[File, Channel]);
        let sorted = ["FX · lauf_a.mf4", "MZ · lauf_a.mf4", "FX · lauf_b.rsp", "fy · lauf_b.rsp"];
        assert_eq!(outline(&spec, ""), sorted);
        // By none of them it is not sorted at all.
        (spec.by.sort_custom, spec.by.descending) = (Levels::NONE, true);
        assert_eq!(outline(&spec, ""), outline(&ViewSpec::default(), ""));
    }

    /// Two files with groups, and a third without any: what is listed, with how many are in each.
    fn with_groups(groups: &[Dimension], arrange: impl Fn(&mut Arranged)) -> Vec<String> {
        let way = |names: &[(u32, &str)]| {
            let groups: Vec<_> =
                names.iter().map(|(id, name)| (GroupId(*id), (*name).to_owned())).collect();
            let text: Vec<&str> = names.iter().map(|(_, name)| *name).collect();
            GroupPath { text: text.join(WITHIN), groups }
        };
        let none = GroupPath::none("(no group)");
        let (run, engine) = (way(&[(0, "run")]), way(&[(0, "run"), (1, "Engine")]));
        let (body, other) = (way(&[(2, "Body")]), way(&[(4, "run"), (5, "Engine")]));
        let all = [
            (rec(1, 0, "a.h5", "t", "s"), &none),
            (rec(1, 1, "a.h5", "v", "km/h"), &run),
            (rec(1, 2, "a.h5", "oil", "K"), &engine),
            (rec(1, 3, "a.h5", "door", "deg"), &body),
            (rec(2, 0, "b.h5", "oil", "K"), &other),
            (rec(2, 1, "b.h5", "fan", "rpm"), &other),
            (rec(3, 0, "c.rsp", "FX", "N"), &none),
        ];
        let mut records: Vec<_> =
            all.iter().map(|(record, group)| ChannelRecord { group, ..*record }).collect();
        let mut by = by(groups).by;
        arrange(&mut by);
        sort(&mut records, &by);
        let files = [(1, "a.h5"), (2, "b.h5"), (3, "c.rsp")];
        let branch = arranged(&records, &by, &files);
        fn lines(branch: &Branch, of: &[ChannelRecord], depth: usize, out: &mut Vec<String>) {
            let dots = ".".repeat(depth);
            let name = |key| of.iter().find(|r| r.key == key).unwrap().name;
            out.extend(branch.series().iter().map(|key| format!("{dots}{}", name(*key))));
            for group in branch.groups() {
                out.push(format!("{dots}{} {}", group.name, group.count));
                lines(&group.below, of, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        lines(&branch, &records, 0, &mut out);
        out
    }

    #[test]
    fn groups_of_files_are_in_one_another_whatever_file_they_are_of() {
        use Dimension::Group;
        let all =
            ["(no group) 2", ".t", ".FX", "run 4", ".v", ".Engine 3", "..oil", "..oil", "..fan"];
        let listed = with_groups(&[Group], |_| ());
        assert_eq!(listed[..9], all);
        assert_eq!(listed[9..], ["Body 1", ".door"], "as the files have them");
        // Sorted by them they are by their names, and what is in none stays before them.
        let listed = with_groups(&[Group], |by| by.sort = By::One(Group));
        assert_eq!(listed[..5], ["(no group) 2", ".t", ".FX", "Body 1", ".door"]);
        let listed = with_groups(&[Group], |by| {
            (by.sort, by.descending) = (By::One(Group), true);
        });
        assert_eq!(listed[3], "run 4");
        // Others are in them, or they in others.
        let listed = with_groups(&[Group, Unit], |_| ());
        let run = ["run 4", ".km/h 1", "..v", ".Engine 3", "..K 2", "...oil", "...oil", "..rpm 1"];
        assert_eq!(listed[5..13], run);
        let listed = with_groups(&[Unit, Group], |_| ());
        let k = listed.iter().position(|line| line == "K 2").unwrap();
        assert_eq!(listed[k..k + 5], ["K 2", ".run 2", "..Engine 2", "...oil", "...oil"]);
        // A file has its own: those are not made here.
        for groups in [&[File, Group][..], &[File, Group, Channel]] {
            assert!(of_own_groups(groups));
            let files =
                ["a.h5 4", ".t", ".v", ".oil", ".door", "b.h5 2", ".oil", ".fan", "c.rsp 1"];
            assert_eq!(with_groups(groups, |_| ())[..9], files);
        }
        let listed = with_groups(&[File, Group, Unit], |_| ());
        assert_eq!(listed[..3], ["a.h5 4", ".(no group) 1", "..s 1"]);
    }

    #[test]
    fn a_group_is_that_of_a_file_if_no_other_has_it() {
        let groups = vec![(GroupId(3), "run".to_owned()), (GroupId(4), "Engine".to_owned())];
        let engine = GroupPath { text: "run › Engine".into(), groups };
        let of = |file, series| ChannelRecord {
            group: &engine,
            ..rec(file, series, "a.h5", "oil", "K")
        };
        let by = by(&[Dimension::Group]).by;
        let branch = arranged(&[of(1, 0), of(1, 1)], &by, &FILES[..1]);
        let run = &branch.groups()[0];
        assert_eq!((run.own, run.path.as_deref()), (Some((1, GroupId(3))), Some("run")));
        let engine = &run.below.groups()[0];
        let path = Some("run › Engine");
        assert_eq!((engine.own, engine.path.as_deref()), (Some((1, GroupId(4))), path));
        let branch = arranged(&[of(1, 0), of(2, 0)], &by, &FILES);
        assert_eq!(branch.groups()[0].own, None);
    }

    #[test]
    fn a_group_is_known_by_what_it_is_in() {
        let branch = arranged(&two_files(), &by(&[File, Unit]).by, &FILES);
        let mut ids = HashSet::new();
        branch.ids(&mut ids);
        assert_eq!(ids.len(), 5, "two files, and three units in them");
        let first = &branch.groups()[0];
        assert_eq!(first.id, file_root(1));
        let unit = &first.below.groups()[0];
        assert_eq!(branch.find(unit.id), Some(unit));
        assert_eq!(unit.below.keys().len(), 2);
        // Two files of one name are two.
        let same = [rec(1, 0, "a.h5", "x", "N"), rec(2, 0, "a.h5", "x", "N")];
        let branch = arranged(&same, &by(&[File]).by, &[(1, "a.h5"), (2, "a.h5")]);
        assert_eq!(branch.groups().len(), 2);
    }

    #[test]
    fn filters_and_tabs_leave_some_out() {
        let mut spec = ViewSpec::default();
        spec.filter.allow_only(Unit, "N".to_owned());
        assert_eq!(outline(&spec, "").len(), 2);
        spec.filter.clear();
        spec.by.tabs = Some(Unit);
        assert_eq!(tab_values(&two_files(), Unit), ["kN", "N", "Nm"]);
        spec.click_tab("N", false);
        spec.click_tab("Nm", true);
        assert_eq!(outline(&spec, "").len(), 3);
    }
}
