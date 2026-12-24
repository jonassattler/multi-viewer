//! When there is something of what a script is run on: the ends of the slider with which the times
//! are picked that a result is made of. They are read in the background, once somebody looks.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use tsmodel::{DatasetHandle, Quantity, TimeBaseId, TimeData, TimeKind};

use super::asked::is_in;
use super::{Derived, MadeOf};
use crate::app::App;
use crate::files::{FileId, SeriesKey};

/// What it is of, and the state that was in: of the files, and of the result it is.
type Of = (MadeOf, u64, u64);

/// What was read; None while it is being read, and in that None where there are no times.
type Found = HashMap<Of, Option<Option<[f64; 2]>>>;

#[derive(Clone, Default)]
pub(super) struct Extents(Arc<Mutex<Found>>);

impl Extents {
    fn with<R>(&self, does: impl FnOnce(&mut Found) -> R) -> R {
        does(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// A series of a file was moved: what is known of that no longer holds.
    pub(super) fn forget(&self, file: FileId) {
        self.with(|all| all.retain(|(of, ..), _| of.file() != file));
    }
}

impl App {
    /// From when to when there is something of what a script is run on, in the times that a
    /// [`Range`](super::Range) of it is in. None while that is read, and where it has no times.
    pub fn extent_of(&self, source: MadeOf) -> Option<[f64; 2]> {
        let made = self.result(source.file()).map_or(0, Derived::made);
        let of = (source, self.post.epoch, made);
        if let Some(found) = self.post.extents.with(|all| all.get(&of).copied()) {
            return found.flatten();
        }
        let handle = self.handle_of(source.file())?;
        // The times that are used, and by how much a series that uses them is moved. What a series
        // of its own is moved by is no part of its times.
        let ds = handle.dataset();
        let within = |s: &tsmodel::SeriesInfo| match source {
            MadeOf::Series(key) => s.id == key.series,
            MadeOf::Group(_, group) => !s.is_master && is_in(&ds, s, group),
            MadeOf::File(_) => !s.is_master,
        };
        let mut used: Vec<(TimeBaseId, f64)> = Vec::new();
        for s in ds.series.iter().filter(|s| within(s)) {
            let key = SeriesKey { file: source.file(), series: s.id };
            let shift = if source.series().is_some() { 0.0 } else { self.transform(key).shift };
            let timed = ds.time_base(s.time_base).is_some_and(|b| b.quantity == Quantity::Time);
            if timed || source.series().is_some() {
                used.push((s.time_base, shift));
            }
        }
        let mut seen = HashSet::new();
        used.retain(|(base, shift)| seen.insert((*base, shift.to_bits())));

        self.post.extents.with(|all| {
            // Of what it was before nobody asks again.
            all.retain(|(is, ..), _| *is != source);
            all.insert(of, None);
        });
        let extents = self.post.extents.clone();
        self.jobs.spawn_quietly(move |_| {
            let mut ends = HashMap::new();
            let mut whole: Option<[f64; 2]> = None;
            for (base, shift) in used {
                let Some([a, b]) = *ends.entry(base).or_insert_with(|| ends_of(&handle, base))
                else {
                    continue;
                };
                let (a, b) = (a + shift, b + shift);
                whole = Some(whole.map_or([a, b], |[from, to]| [from.min(a), to.max(b)]));
            }
            // Of a single moment there is nothing to pick.
            let whole = whole.filter(|[a, b]| a < b);
            extents.with(|all| {
                if let Some(found) = all.get_mut(&of) {
                    *found = Some(whole);
                }
            });
        });
        None
    }
}

/// When a time begins and ends. Of one that a file has as a series only the first and the last
/// sample are read, unless they are no ends.
fn ends_of(handle: &DatasetHandle, base: TimeBaseId) -> Option<[f64; 2]> {
    let ds = handle.dataset();
    let b = ds.time_base(base)?;
    let last = b.len.checked_sub(1)?;
    if let TimeKind::Series(id) = b.kind {
        let one = |at: u64| handle.series_range(id, at..at + 1).ok()?.to_f64()?.first().copied();
        if let (Some(a), Some(b)) = (one(0), one(last)) {
            if a.is_finite() && b.is_finite() && a < b {
                return Some([a, b]);
            }
        }
    }
    match handle.time(base).ok()? {
        TimeData::Uniform { start, step, .. } => {
            let end = start + step * last as f64;
            Some([start.min(end), start.max(end)])
        }
        TimeData::Explicit(times) => {
            let known = times.iter().filter(|t| t.is_finite());
            let ends =
                known.fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], &t| [a.min(t), b.max(t)]);
            (ends[0] <= ends[1]).then_some(ends)
        }
    }
}
