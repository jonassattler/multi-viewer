//! Opening files of any supported format as a [`tsmodel::DatasetHandle`].
//!
//! The format is recognised from the file's first bytes, not its extension: RPC III files
//! come as `.rsp`, `.tim`, `.drv`, `.rpc`…, MDF as `.mf4`, `.mdf`, `.dat`…, HDF5 as `.h5`,
//! `.hdf5`, `.mat`, `.nc`…. Only a CSV file says nothing of itself: it is one if it looks like a
//! table, and what is called `.csv` or `.tsv` is one with less to show for it.

pub mod csv_source;
pub mod dbc_overlay;
pub mod hdf5_source;
pub mod mdf_source;
pub mod parquet_source;
pub mod rpc3_source;
mod table;

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use tsmodel::{DatasetHandle, Error, Result};

pub use dbc_overlay::{apply_dbc, can_frames, embedded_dbcs, CanFrames, DbcReport};
pub use table::Layout;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Mdf,
    Rpc3,
    Parquet,
    Hdf5,
    /// CSV and TSV.
    Csv,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Format::Mdf => "MDF",
            Format::Rpc3 => "RPC III",
            Format::Parquet => "Parquet",
            Format::Hdf5 => "HDF5",
            Format::Csv => "CSV",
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
    if head.starts_with(hdf5_source::SIGNATURE) {
        return Some(Format::Hdf5);
    }
    if rpc3::Rpc3File::sniff(head) {
        return Some(Format::Rpc3);
    }
    None
}

pub fn sniff(path: &Path) -> Result<Option<Format>> {
    // To open a pipe waits for somebody who writes to it.
    if !std::fs::metadata(path)?.is_file() {
        return Err(Error::Unsupported(format!("{}: not a file", path.display())));
    }
    let mut head = [0u8; 128];
    let mut f = std::fs::File::open(path)?;
    let mut n = 0;
    while n < head.len() {
        match f.read(&mut head[n..])? {
            0 => break,
            k => n += k,
        }
    }
    if let Some(format) = sniff_bytes(&head[..n]) {
        return Ok(Some(format));
    }
    // HDF5 may begin further in, at 512 and its doubles: MATLAB puts a text of its own first.
    let size = f.metadata()?.len();
    let mut at = 512;
    while at < size.min(1 << 30) {
        let mut mark = [0u8; hdf5_source::SIGNATURE.len()];
        f.seek(SeekFrom::Start(at))?;
        if f.read_exact(&mut mark).is_ok() && mark == *hdf5_source::SIGNATURE {
            return Ok(Some(Format::Hdf5));
        }
        at *= 2;
    }
    // Any other is a text with a table in it, or none of these.
    let mut beginning = Vec::new();
    f.seek(SeekFrom::Start(0))?;
    f.take(csv_source::LOOKED_AT as u64).read_to_end(&mut beginning)?;
    Ok(csv_source::is_one(path, &beginning).then_some(Format::Csv))
}

/// How far opening a file is, seen from another thread, and the way to stop it.
#[derive(Debug, Default)]
pub struct Progress {
    found: AtomicUsize,
    cancelled: AtomicBool,
}

impl Progress {
    /// How many datasets were gone through so far; stays 0 for formats that need no search.
    pub fn found(&self) -> usize {
        self.found.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    fn add(&self, n: usize) {
        self.found.fetch_add(n, Ordering::Relaxed);
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Debug)]
pub struct OpenOptions {
    /// How to read a table, Parquet or CSV.
    pub layout: Layout,
    /// Files up to this size are read whole right after opening (by [`open_and_load`]).
    pub eager_bytes: u64,
    /// What a time is called besides what is known: it comes before that. For formats that do not
    /// say themselves what their time is, Parquet, HDF5 and CSV.
    pub time_names: Option<regex::Regex>,
}

impl Default for OpenOptions {
    fn default() -> Self {
        OpenOptions { layout: Layout::Auto, eager_bytes: 64 * 1024 * 1024, time_names: None }
    }
}

/// Open a file: its description now, its samples on request.
pub fn open(path: &Path, options: &OpenOptions) -> Result<Arc<DatasetHandle>> {
    open_watched(path, options, &Progress::default())
}

/// [`open`], with how far it is in `progress`.
pub fn open_watched(
    path: &Path,
    options: &OpenOptions,
    progress: &Progress,
) -> Result<Arc<DatasetHandle>> {
    // The libraries for some of the formats fall over files that are damaged.
    tsmodel::guarded(|| opened(path, options, progress))
}

fn opened(path: &Path, options: &OpenOptions, progress: &Progress) -> Result<Arc<DatasetHandle>> {
    let format = sniff(path)?.ok_or_else(|| {
        let formats = "MDF, RPC III, Parquet, HDF5, CSV or TSV";
        Error::Unsupported(format!("{}: not an {formats} file", path.display()))
    })?;
    let names = options.time_names.as_ref();
    let (dataset, source) = match format {
        Format::Rpc3 => rpc3_source::open(path)?,
        Format::Parquet => parquet_source::open(path, &options.layout, names)?,
        Format::Mdf => mdf_source::open(path)?,
        Format::Hdf5 => hdf5_source::open(path, names, progress)?,
        Format::Csv => csv_source::open(path, &options.layout, names, progress)?,
    };
    source.check()?;
    Ok(DatasetHandle::new(dataset, source))
}

/// Whether a file is small enough to read whole up front. HDF5 files never are: their
/// datasets are read one by one, when they are looked at.
pub fn is_small(handle: &DatasetHandle, options: &OpenOptions) -> bool {
    let origin = &handle.dataset().origin;
    origin.format != Format::Hdf5.name() && origin.size <= options.eager_bytes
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
