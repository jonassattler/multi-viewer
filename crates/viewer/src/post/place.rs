//! Where results are in the tree: each under what it was made from, in the order they were made;
//! or where the user dragged it.

use std::collections::{HashMap, HashSet};

use super::{Derived, MadeOf};
use crate::app::App;
use crate::files::{FileId, OpenFile};

/// Where a result was dragged to: under what, if not under its source, and which of those there it
/// is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    under: Option<MadeOf>,
    rank: Option<usize>,
}

/// Where a result that is dragged is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// Under a file, a group, a series or another result, after all that is there.
    Into(MadeOf),
    /// Beside another result.
    Before(FileId),
    After(FileId),
}

/// What each result is under, as it is listed.
pub struct Places(HashMap<FileId, MadeOf>);

impl Places {
    pub fn of(files: &[OpenFile], results: &[Derived]) -> Places {
        let made: HashSet<FileId> = results.iter().map(|d| d.id).collect();
        let dataset = |id: FileId| files.iter().find(|f| f.id == id)?.dataset.as_ref();
        let there = |of: &MadeOf| match *of {
            MadeOf::File(id) => dataset(id).is_some(),
            MadeOf::Group(id, group) => dataset(id).is_some_and(|ds| ds.group(group).is_some()),
            MadeOf::Series(key) => {
                made.contains(&key.file)
                    || dataset(key.file).is_some_and(|ds| ds.series(key.series).is_some())
            }
        };
        // What it was put under can be gone: it is under its source again then.
        let under = |d: &Derived| d.placed.under.filter(there).unwrap_or(d.source);
        let mut places = Places(results.iter().map(|d| (d.id, under(d))).collect());
        // And that can be under it by now.
        let astray = |places: &Places| {
            let own = |d: &&Derived| {
                let under = places.0[&d.id];
                under != d.source && places.within(under, d.id)
            };
            results.iter().find(own).map(|d| (d.id, d.source))
        };
        while let Some((id, source)) = astray(&places) {
            places.0.insert(id, source);
        }
        places
    }

    /// What a result is under; none if it is no result.
    pub fn under(&self, id: FileId) -> Option<MadeOf> {
        self.0.get(&id).copied()
    }

    /// Whether something is this result, or anywhere under it.
    pub fn within(&self, of: MadeOf, id: FileId) -> bool {
        let up = |at: &MadeOf| self.under(at.file());
        std::iter::successors(Some(of), up).take(self.0.len() + 1).any(|at| at.file() == id)
    }

    /// Of these results the ones under something, as they are listed: the ones that were put
    /// somewhere in their order, and then the others.
    pub fn listed<'a>(&self, results: &'a [Derived], of: MadeOf) -> Vec<&'a Derived> {
        let mut all: Vec<&Derived> =
            results.iter().filter(|d| self.under(d.id) == Some(of)).collect();
        // One that is back under its source has no place there yet.
        let here = |d: &Derived| d.placed.under.unwrap_or(d.source) == of;
        all.sort_by_key(|d| d.placed.rank.filter(|_| here(d)).unwrap_or(usize::MAX));
        all
    }
}

impl App {
    fn places(&self) -> Places {
        Places::of(&self.files, &self.post.results)
    }

    /// What a result would be under there; none where it cannot be.
    fn spot_under(&self, places: &Places, id: FileId, spot: Spot) -> Option<MadeOf> {
        let under = match spot {
            Spot::Into(of) => of,
            Spot::Before(other) | Spot::After(other) => places.under(other)?,
        };
        // Not under itself, and not beside itself: that is where it is.
        let beside = matches!(spot, Spot::Before(other) | Spot::After(other) if other == id);
        (!beside && !places.within(under, id)).then_some(under)
    }

    pub(crate) fn can_place(&self, id: FileId, spot: Spot) -> bool {
        self.spot_under(&self.places(), id, spot).is_some()
    }

    /// Whether a result was put under something else than what it was made from.
    pub(crate) fn is_elsewhere(&self, id: FileId) -> bool {
        self.result(id).is_some_and(|d| d.placed.under.is_some())
    }

    /// List a result somewhere else in the tree. What it is made from stays as it is.
    pub(crate) fn place_result(&mut self, id: FileId, spot: Spot) {
        let places = self.places();
        let Some(under) = self.spot_under(&places, id, spot) else { return };
        let there = places.listed(&self.post.results, under).into_iter().map(|d| d.id);
        let mut there: Vec<FileId> = there.filter(|other| *other != id).collect();
        let of = |other: FileId| there.iter().position(|id| *id == other);
        let at = match spot {
            Spot::Into(_) => None,
            Spot::Before(other) => of(other),
            Spot::After(other) => of(other).map(|at| at + 1),
        };
        there.insert(at.unwrap_or(there.len()), id);
        for d in &mut self.post.results {
            if let Some(rank) = there.iter().position(|id| *id == d.id) {
                d.placed.rank = Some(rank);
            }
            if d.id == id {
                d.placed.under = Some(under).filter(|under| *under != d.source);
            }
        }
        self.generation += 1;
    }
}
