//! The one interface every file format implements: read a series, or part of one, from
//! wherever it lives. Opening a file (building its [`Dataset`]) is format-specific and
//! happens before; a `Source` only fetches samples on request.

use std::ops::Range;
use std::sync::Arc;

use crate::dataset::{Dataset, GroupId, SeriesId, TimeBaseId};
use crate::error::{Error, Result};
use crate::meta::Metadata;
use crate::values::{F64s, Values};

/// The x values of a time base, as cheap as the file allows.
#[derive(Clone, Debug, PartialEq)]
pub enum TimeData {
    Uniform { start: f64, step: f64, len: u64 },
    Explicit(F64s),
}

impl TimeData {
    pub fn len(&self) -> u64 {
        match self {
            TimeData::Uniform { len, .. } => *len,
            TimeData::Explicit(v) => v.len() as u64,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, i: u64) -> Option<f64> {
        match self {
            TimeData::Uniform { start, step, len } => (i < *len).then(|| start + step * i as f64),
            TimeData::Explicit(v) => v.get(i as usize).copied(),
        }
    }

    pub fn first(&self) -> Option<f64> {
        self.get(0)
    }

    pub fn last(&self) -> Option<f64> {
        self.len().checked_sub(1).and_then(|i| self.get(i))
    }

    /// Every x as a vector (allocates for a uniform base).
    pub fn to_vec(&self) -> Vec<f64> {
        match self {
            TimeData::Uniform { start, step, len } => {
                (0..*len).map(|i| start + step * i as f64).collect()
            }
            TimeData::Explicit(v) => v.to_vec(),
        }
    }
}

/// What a source may ask of the dataset it belongs to while reading: a derived source
/// (decoded CAN signals) reads the raw frames through this, cached like everything else.
pub trait Context: Sync {
    fn dataset(&self) -> Arc<Dataset>;
    fn series(&self, id: SeriesId) -> Result<Arc<Values>>;
    fn time(&self, id: TimeBaseId) -> Result<TimeData>;
}

/// What [`Source::read_metadata`] is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Group(GroupId),
    Series(SeriesId),
}

/// Reads the samples of one file (or of an overlay on it).
///
/// Implementations must be cheap to call concurrently: the viewer reads from worker threads.
pub trait Source: Send + Sync {
    /// The samples of a series: all of them, or the `range` of sample indices.
    fn read_series(
        &self,
        ctx: &dyn Context,
        id: SeriesId,
        range: Option<Range<u64>>,
    ) -> Result<Values>;

    /// Many whole series at once. A format whose samples are interleaved (MDF records)
    /// overrides this to read each block once for all the series in it.
    fn read_many(&self, ctx: &dyn Context, ids: &[SeriesId]) -> Vec<Result<Values>> {
        ids.iter().map(|&id| self.read_series(ctx, id, None)).collect()
    }

    /// Which series are best read together, in one [`read_many`](Source::read_many): those
    /// of one batch. Batches are read in parallel. By default every series is a batch of
    /// its own; MDF puts the channels of one channel group, whose records hold them all,
    /// into one.
    fn batch_of(&self, id: SeriesId) -> u64 {
        u64::from(id.0)
    }

    /// The x values of a time base of kind [`crate::TimeKind::Source`].
    fn read_time(
        &self,
        ctx: &dyn Context,
        id: TimeBaseId,
        range: Option<Range<u64>>,
    ) -> Result<Vec<f64>> {
        let _ = (ctx, range);
        Err(Error::Unsupported(format!("time base {} has no values of its own", id.0)))
    }

    /// Metadata the [`Dataset`] leaves out, as keeping it for every series would take more
    /// memory than the rest of a large file's description (HDF5 attributes). None where the
    /// dataset has all there is.
    fn read_metadata(&self, ctx: &dyn Context, of: Item) -> Result<Option<Metadata>> {
        let _ = (ctx, of);
        Ok(None)
    }

    /// Whether what was read until now was in the file: an error where another program has made it
    /// shorter since it was opened. It is asked for after everything that is read.
    fn check(&self) -> Result<()> {
        Ok(())
    }
}
