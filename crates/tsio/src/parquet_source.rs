//! Parquet files, as a [`Table`] of columns ([`crate::table`]). Opening reads only the footer; a
//! series is read when asked, one projected column at a time.

use std::fs::File;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arrow_array::{Array, ArrayRef};
use arrow_schema::{Field, Fields};
use bytes::Bytes;
use parquet::arrow::arrow_reader::{
    ArrowReaderMetadata, ArrowReaderOptions, ParquetRecordBatchReaderBuilder, RowSelection,
};
use parquet::arrow::ProjectionMask;
use regex::Regex;
use tsmodel::{Dataset, Error, MetaValue, Origin, Result, Source};

pub use crate::table::Layout;
use crate::table::{aerr, series_of, Table};

fn perr(e: parquet::errors::ParquetError) -> Error {
    Error::Format(format!("Parquet: {e}"))
}

#[derive(Clone)]
enum Input {
    Path(PathBuf),
    Memory(Bytes),
}

struct ParquetTable {
    input: Input,
    meta: ArrowReaderMetadata,
}

/// `names` is what its time may be called besides what is known.
pub fn open(
    path: &Path,
    layout: &Layout,
    names: Option<&Regex>,
) -> Result<(Dataset, Arc<dyn Source>)> {
    open_input(Input::Path(path.to_owned()), Origin::from_path(path, "Parquet"), layout, names)
}

/// Open Parquet bytes held in memory (tests, embedded files).
pub fn open_bytes(bytes: Bytes, name: &str, layout: &Layout) -> Result<(Dataset, Arc<dyn Source>)> {
    let mut origin = Origin::from_path(name, "Parquet");
    origin.size = bytes.len() as u64;
    open_input(Input::Memory(bytes), origin, layout, None)
}

fn load_meta(input: &Input) -> Result<ArrowReaderMetadata> {
    let options = ArrowReaderOptions::new();
    match input {
        Input::Path(p) => ArrowReaderMetadata::load(&File::open(p)?, options).map_err(perr),
        Input::Memory(b) => ArrowReaderMetadata::load(b, options).map_err(perr),
    }
}

impl ParquetTable {
    /// Read one root column, whole or a row range, as one array.
    fn read_root(&self, root: usize, rows: Option<Range<usize>>) -> Result<ArrayRef> {
        macro_rules! build {
            ($reader:expr) => {{
                let schema = self.meta.parquet_schema().clone();
                let mut builder =
                    ParquetRecordBatchReaderBuilder::new_with_metadata($reader, self.meta.clone())
                        .with_projection(ProjectionMask::roots(&schema, [root]))
                        .with_batch_size(64 * 1024);
                if let Some(r) = rows.clone() {
                    builder = builder.with_row_selection(RowSelection::from_consecutive_ranges(
                        std::iter::once(r),
                        self.rows(),
                    ));
                }
                let reader = builder.build().map_err(perr)?;
                let mut parts = Vec::new();
                for batch in reader {
                    parts.push(batch.map_err(aerr)?.column(0).clone());
                }
                parts
            }};
        }
        let parts = match &self.input {
            Input::Path(p) => build!(File::open(p)?),
            Input::Memory(b) => build!(b.clone()),
        };
        if parts.is_empty() {
            let field = &self.meta.schema().fields()[root];
            return Ok(arrow_array::new_empty_array(field.data_type()));
        }
        let refs: Vec<&dyn Array> = parts.iter().map(|a| a.as_ref()).collect();
        arrow_select::concat::concat(&refs).map_err(aerr)
    }
}

impl Table for ParquetTable {
    fn fields(&self) -> &Fields {
        self.meta.schema().fields()
    }

    fn rows(&self) -> usize {
        self.meta.metadata().file_metadata().num_rows().max(0) as usize
    }

    fn read(&self, roots: &[usize], rows: Option<Range<usize>>) -> Result<Vec<ArrayRef>> {
        roots.iter().map(|&root| self.read_root(root, rows.clone())).collect()
    }

    fn type_of(&self, _: usize, field: &Field) -> (&'static str, String) {
        ("parquet type", field.data_type().to_string())
    }
}

fn open_input(
    input: Input,
    mut origin: Origin,
    layout: &Layout,
    names: Option<&Regex>,
) -> Result<(Dataset, Arc<dyn Source>)> {
    let meta = load_meta(&input)?;
    let file_meta = meta.metadata().file_metadata().clone();
    origin.format_version = Some(format!("{}", file_meta.version()));
    let mut ds = Dataset::new(origin);
    if let Some(kv) = file_meta.key_value_metadata() {
        for entry in kv {
            // Arrow's own serialised schema is noise to a reader.
            if entry.key == "ARROW:schema" {
                continue;
            }
            ds.metadata.insert(
                entry.key.clone(),
                MetaValue::Text(entry.value.clone().unwrap_or_default()),
            );
        }
    }
    if let Some(by) = file_meta.created_by() {
        ds.metadata.insert("created by".into(), MetaValue::Text(by.to_owned()));
    }
    ds.metadata.insert("rows".into(), MetaValue::UInt(file_meta.num_rows().max(0) as u64));
    ds.metadata
        .insert("row groups".into(), MetaValue::UInt(meta.metadata().num_row_groups() as u64));
    series_of(ds, ParquetTable { input, meta }, layout, names)
}
