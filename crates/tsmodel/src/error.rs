use std::ops::Range;

/// Everything that can go wrong between a file on disk and a column of values.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The file is not what its reader expected (corrupt, truncated, unsupported feature).
    #[error("{0}")]
    Format(String),
    #[error("unknown series id {0}")]
    UnknownSeries(u32),
    #[error("unknown time base id {0}")]
    UnknownTimeBase(u32),
    #[error("range {}..{} is out of bounds for length {len}", range.start, range.end)]
    Range { range: Range<u64>, len: u64 },
    #[error("{0}")]
    Unsupported(String),
}

impl Error {
    pub fn format(message: impl Into<String>) -> Self {
        Error::Format(message.into())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Check `range` against `len`, the shape every range-taking read uses.
pub fn check_range(range: &Range<u64>, len: u64) -> Result<()> {
    if range.start > range.end || range.end > len {
        return Err(Error::Range { range: range.clone(), len });
    }
    Ok(())
}
