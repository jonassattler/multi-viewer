//! The internal, format-agnostic model of time-series data.
//!
//! Every reader (MDF, RPC III, Parquet, …) turns its file into a [`Dataset`]: a list of
//! [`SeriesInfo`] that each point at a shared [`TimeBase`], plus groups and metadata. The
//! samples stay on disk until asked for through a [`Source`]; a [`DatasetHandle`] asks and
//! keeps what it got.

pub mod bitmap;
pub mod dataset;
pub mod error;
pub mod handle;
pub mod held;
pub mod meta;
pub mod records;
pub mod source;
pub mod timeguess;
pub mod track;
pub mod ucum;
pub mod values;

pub use bitmap::Bitmap;
pub use dataset::{
    Confidence, Dataset, Group, GroupId, GroupKind, Origin, Quantity, SeriesId, SeriesInfo,
    TimeBase, TimeBaseId, TimeKind, ValueTable,
};
pub use error::{check_range, Error, Result};
pub use handle::{guarded, parallel, parallel_map, reader_threads, DatasetHandle, TimeOverride};
pub use meta::{MetaValue, Metadata};
pub use records::Records;
pub use source::{Context, Item, Source, TimeData};
pub use track::{Drawn, Pass, Stay, Track};
pub use ucum::{UcumStatus, Unit};
pub use values::{DType, Data, F64s, Stats, Values, VarArray};
