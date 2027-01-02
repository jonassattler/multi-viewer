//! What the row of a series says: its name, its file, its groups and its unit, in the order that is
//! set, as far as nothing above it in the tree does. Two series of one name are told apart by that, and
//! of their groups only as much is said as they do not have in common.

use std::collections::HashMap;

use tsmodel::SeriesInfo;

use super::{Dimension, GroupPath};
use crate::names::WITHIN;

/// What the row of a series says of it, in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Label([Option<Dimension>; Dimension::ALL.len()]);

impl Label {
    pub fn of(parts: &[Dimension]) -> Label {
        let mut label = Label::default();
        for (place, part) in label.0.iter_mut().zip(parts) {
            *place = Some(*part);
        }
        label
    }

    pub fn parts(self) -> impl Iterator<Item = Dimension> {
        self.0.into_iter().flatten()
    }

    pub fn has(self, part: Dimension) -> bool {
        self.parts().any(|is| is == part)
    }

    /// What it says of one that `has` those. Where that is no more than a unit it says the name too,
    /// whatever says it already: a unit alone is nothing to call a series by.
    pub fn said(self, has: impl Fn(Dimension) -> bool) -> Vec<Dimension> {
        let mut parts: Vec<Dimension> = self.parts().filter(|part| has(*part)).collect();
        if parts.iter().all(|part| *part == Dimension::Unit) {
            parts.insert(0, Dimension::Channel);
        }
        parts
    }
}

/// Which of the groups on some ways are the same in all of them: so many at the start and at the end,
/// and where all ways are as long also these.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Common {
    start: usize,
    end: usize,
    at: Vec<usize>,
}

impl Common {
    /// Of ways that are all different. Of each there is something left.
    fn of(ways: &[&GroupPath]) -> Common {
        let Some((first, others)) = ways.split_first().filter(|(_, others)| !others.is_empty())
        else {
            return Common::default();
        };
        let name = |way: &GroupPath, at: usize| way.groups[at].1.clone();
        let long = first.groups.len();
        if others.iter().all(|way| way.groups.len() == long) {
            let same = |at: &usize| others.iter().all(|way| name(way, *at) == name(first, *at));
            return Common { at: (0..long).filter(same).collect(), ..Common::default() };
        }
        let least = ways.iter().map(|way| way.groups.len()).min().unwrap_or(0);
        let most = least.saturating_sub(1);
        let from_start = |at: &usize| others.iter().all(|way| name(way, *at) == name(first, *at));
        let start = (0..most).take_while(from_start).count();
        let back = |way: &GroupPath, at: usize| name(way, way.groups.len() - 1 - at);
        let from_end = |at: &usize| others.iter().all(|way| back(way, *at) == back(first, *at));
        let end = (0..most - start).take_while(from_end).count();
        Common { start, end, at: Vec::new() }
    }

    /// A way with an ellipsis for what is the same in all.
    fn without(&self, way: &GroupPath) -> String {
        const LEFT_OUT: &str = "…";
        let long = way.groups.len();
        let mut said: Vec<&str> = Vec::new();
        for (at, (_, name)) in way.groups.iter().enumerate() {
            let same = at < self.start || at + self.end >= long || self.at.contains(&at);
            match same {
                false => said.push(name),
                true if said.last() == Some(&LEFT_OUT) => {}
                true => said.push(LEFT_OUT),
            }
        }
        said.join(WITHIN)
    }
}

/// How the groups of series are said in their rows.
#[derive(Clone, Debug, Default)]
pub struct Shortened {
    /// Whether they are in different ones at all.
    differ: bool,
    /// What is the same in all there are, and in those that series of one name are in.
    all: Common,
    by_name: HashMap<String, Common>,
}

impl Shortened {
    /// For the series of some files, each with the ways of its groups, by their ids; none of a file
    /// whose groups are nothing to go by.
    pub fn of<'a>(
        files: impl Iterator<Item = (&'a [SeriesInfo], Option<&'a [GroupPath]>)>,
    ) -> Shortened {
        // Each way once, as files can have the same.
        let mut ways: Vec<&GroupPath> = Vec::new();
        let mut known: HashMap<&str, usize> = HashMap::new();
        let (mut in_none, mut of_name) = (false, HashMap::<&str, Vec<usize>>::new());
        for (series, paths) in files {
            let number = |path: &'a GroupPath| {
                *known.entry(&path.text).or_insert_with(|| {
                    ways.push(path);
                    ways.len() - 1
                })
            };
            let numbers: Vec<usize> = paths.unwrap_or_default().iter().map(number).collect();
            for s in series {
                let way = s.group.and_then(|group| numbers.get(group.0 as usize));
                let Some(&way) = way else {
                    in_none = true;
                    continue;
                };
                let of_it = of_name.entry(&s.name).or_default();
                if of_it.last() != Some(&way) {
                    of_it.push(way);
                }
            }
        }
        let mut there = vec![false; ways.len()];
        of_name.values().flatten().for_each(|way| there[*way] = true);
        let there: Vec<&GroupPath> =
            ways.iter().zip(there).filter(|(_, there)| *there).map(|(way, _)| *way).collect();
        let several = |(name, mut of_it): (&str, Vec<usize>)| {
            of_it.sort_unstable();
            of_it.dedup();
            let of_it: Vec<&GroupPath> = of_it.into_iter().map(|way| ways[way]).collect();
            (of_it.len() > 1).then(|| (name.to_owned(), Common::of(&of_it)))
        };
        Shortened {
            differ: there.len() + usize::from(in_none) > 1,
            all: Common::of(&there),
            by_name: of_name.into_iter().filter_map(several).collect(),
        }
    }

    /// The groups on `way` for the row of a series that is called `name`: nothing where it is in none,
    /// or where all series are in the same.
    pub fn said(&self, way: &GroupPath, name: &str) -> Option<String> {
        let common = self.by_name.get(name).unwrap_or(&self.all);
        (self.differ && !way.groups.is_empty()).then(|| common.without(way))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsmodel::GroupId;

    fn way(names: &[&str]) -> GroupPath {
        let groups = names.iter().map(|name| (GroupId(0), (*name).to_owned())).collect();
        GroupPath { text: names.join(WITHIN), groups }
    }

    fn shortened(ways: &[&[&str]]) -> Vec<String> {
        let ways: Vec<GroupPath> = ways.iter().map(|names| way(names)).collect();
        let common = Common::of(&ways.iter().collect::<Vec<_>>());
        ways.iter().map(|way| common.without(way)).collect()
    }

    #[test]
    fn what_groups_have_in_common_is_left_out() {
        assert_eq!(shortened(&[&["run", "engine"], &["run", "body"]]), ["… › engine", "… › body"]);
        let runs: [&[&str]; 2] = [&["run 1", "engine", "oil"], &["run 2", "engine", "oil"]];
        assert_eq!(shortened(&runs), ["run 1 › …", "run 2 › …"]);
        let sides: [&[&str]; 2] = [&["a", "x", "left", "y"], &["b", "x", "right", "y"]];
        assert_eq!(shortened(&sides), ["a › … › left › …", "b › … › right › …"]);
        // Nothing in common, and a single one.
        assert_eq!(shortened(&[&["a", "b"], &["c", "d"]]), ["a › b", "c › d"]);
        assert_eq!(shortened(&[&["a", "b"]]), ["a › b"]);
    }

    /// However far in they are, something is left of each, and no two are the same.
    #[test]
    fn groups_at_different_depths_are_still_told_apart() {
        assert_eq!(shortened(&[&["a"], &["a", "b"]]), ["a", "a › b"]);
        assert_eq!(shortened(&[&["a", "x"], &["a", "b", "x"]]), ["… › x", "… › b › x"]);
        assert_eq!(shortened(&[&["p", "x", "e"], &["q", "x", "y", "e"]])[0], "p › x › …");
        let all: [&[&str]; 5] =
            [&["a", "b"], &["a", "c", "b"], &["a", "b", "b"], &["a", "a", "a", "b"], &["a", "d"]];
        let said = shortened(&all);
        for (i, one) in said.iter().enumerate() {
            assert!(!said[..i].contains(one) && one.as_str() != "…", "{said:?}");
        }
    }

    #[test]
    fn a_unit_alone_is_nothing_to_call_a_series_by() {
        use Dimension::{Channel, File, Group, Unit};
        let all = Label::of(&[Channel, File, Group, Unit]);
        assert_eq!(all.said(|part| part != Group), [Channel, File, Unit]);
        let rest = Label::of(&[Group, Unit]);
        assert!(rest.has(Group) && !rest.has(File));
        assert_eq!(rest.said(|_| true), [Group, Unit]);
        assert_eq!(rest.said(|part| part != Group), [Channel, Unit]);
        assert_eq!(rest.said(|_| false), [Channel]);
    }
}
