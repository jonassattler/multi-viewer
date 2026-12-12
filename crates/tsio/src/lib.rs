//! Opening files of any supported format as a [`tsmodel::DatasetHandle`].
//!
//! The format is recognised from the file's first bytes, not its extension: RPC III files
//! come as `.rsp`, `.tim`, `.drv`, `.rpc`…, MDF as `.mf4`, `.mdf`, `.dat`….

pub mod dbc_overlay;
pub mod mdf_source;
pub mod parquet_source;
pub mod rpc3_source;

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use tsmodel::{DatasetHandle, Error, Result};

pub use dbc_overlay::{apply_dbc, can_frames, embedded_dbcs, CanFrames, DbcReport};
pub use parquet_source::Layout as ParquetLayout;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Mdf,
    Rpc3,
    Parquet,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Format::Mdf => "MDF",
            Format::Rpc3 => "RPC III",
            Format::Parquet => "Parquet",
        }
    }
}

/// Recognise a format from the first bytes of a file.
pub fn sniff_bytes(head: &[u8]) -> Option<Format> {
    if head.starts_with(b"MDF     ") || head.starts_with(b"UnFinMF ") {
        return Some(Format::Mdf);
    }
    if head.starts_with(b"PAR1") {
        return Some(Format::Parquet);
    }
    if rpc3::Rpc3File::sniff(head) {
        return Some(Format::Rpc3);
    }
    None
}

pub fn sniff(path: &Path) -> Result<Option<Format>> {
    let mut head = [0u8; 128];
    let mut f = std::fs::File::open(path)?;
    let mut n = 0;
    while n < head.len() {
        match f.read(&mut head[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(sniff_bytes(&head[..n]))
}

#[derive(Clone, Debug)]
pub struct OpenOptions {
    pub parquet_layout: ParquetLayout,
    /// Files up to this size are read whole right after opening (by [`open_and_load`]).
    pub eager_bytes: u64,
}

impl Default for OpenOptions {
    fn default() -> Self {
        OpenOptions { parquet_layout: ParquetLayout::Auto, eager_bytes: 64 * 1024 * 1024 }
    }
}

/// Open a file: its description now, its samples on request.
pub fn open(path: &Path, options: &OpenOptions) -> Result<Arc<DatasetHandle>> {
    let format = sniff(path)?.ok_or_else(|| {
        Error::Unsupported(format!("{}: not an MDF, RPC III or Parquet file", path.display()))
    })?;
    let (dataset, source) = match format {
        Format::Rpc3 => rpc3_source::open(path)?,
        Format::Parquet => parquet_source::open(path, &options.parquet_layout)?,
        Format::Mdf => mdf_source::open(path)?,
    };
    Ok(DatasetHandle::new(dataset, source))
}

/// Whether a file is small enough to read whole up front.
pub fn is_small(handle: &DatasetHandle, options: &OpenOptions) -> bool {
    handle.dataset().origin.size <= options.eager_bytes
}

/// Series that could not be read, with why.
pub type LoadErrors = Vec<(tsmodel::SeriesId, Error)>;

/// Open, and read everything at once when the file is small. Errors of single series are
/// returned beside the handle rather than failing the open.
pub fn open_and_load(
    path: &Path,
    options: &OpenOptions,
) -> Result<(Arc<DatasetHandle>, LoadErrors)> {
    let handle = open(path, options)?;
    let errors = if is_small(&handle, options) { handle.load_all() } else { Vec::new() };
    Ok((handle, errors))
}
