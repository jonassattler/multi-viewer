//! What a file holds, as the viewer sees it: series, the time bases they share, a tree of
//! groups, and metadata. A `Dataset` describes; the values themselves are read through a
//! [`crate::Source`] and held by a [`crate::DatasetHandle`].

use std::path::PathBuf;
use std::time::SystemTime;

use crate::meta::Metadata;
use crate::ucum::Unit;
use crate::values::DType;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SeriesId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimeBaseId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GroupId(pub u32);

/// Which file a dataset came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    pub path: PathBuf,
    /// "MDF", "RPC III", "Parquet", …
    pub format: String,
    /// "4.10", "3.30", …
    pub format_version: Option<String>,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl Origin {
    /// Fill path, size and mtime from the file system.
    pub fn from_path(path: impl Into<PathBuf>, format: &str) -> Origin {
        let path = path.into();
        let meta = std::fs::metadata(&path).ok();
        Origin {
            size: meta.as_ref().map_or(0, |m| m.len()),
            modified: meta.and_then(|m| m.modified().ok()),
            path,
            format: format.to_owned(),
            format_version: None,
        }
    }

    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map_or_else(|| self.path.display().to_string(), |n| n.to_string_lossy().into_owned())
    }
}

/// What an x axis measures. Only `Time` is a time; the others are why a time base can be
/// ambiguous (an MDF angle master, a sample counter).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantity {
    Time,
    Angle,
    Distance,
    Index,
    Other,
}

/// How sure the reader is that this is the right x for its series.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    /// No usable x found: the sample index stands in.
    Unknown,
    /// Picked by a heuristic (a column called "time" that is monotonic).
    Guessed,
    /// The file says so (an MDF time master, RPC3 DELTA_T, a timestamp column).
    Certain,
    /// Chosen by the user.
    User,
}

impl Confidence {
    /// Whether the UI should flag the time base for the user to check.
    pub fn needs_attention(self) -> bool {
        matches!(self, Confidence::Unknown | Confidence::Guessed)
    }
}

/// Where the x values of a time base come from.
#[derive(Clone, Debug, PartialEq)]
pub enum TimeKind {
    /// x_i = start + i * step; stored as two numbers whatever the length.
    Uniform { start: f64, step: f64 },
    /// x_i = start + n_i * step, where n_i are the values of an integer series of the same
    /// dataset, or the number of the sample if there is none.
    Counted { index: Option<SeriesId>, start: f64, step: f64 },
    /// The values of a numeric series of the same dataset (an MDF master channel, a
    /// Parquet time column).
    Series(SeriesId),
    /// Read through the source's `read_time` (timestamps that are not a series of their own,
    /// such as a decoded CAN message's frame times).
    Source,
}

impl TimeKind {
    /// The series whose values it is made of, if it is made of one.
    pub fn series(&self) -> Option<SeriesId> {
        match self {
            TimeKind::Series(id) => Some(*id),
            TimeKind::Counted { index, .. } => *index,
            TimeKind::Uniform { .. } | TimeKind::Source => None,
        }
    }
}

/// An x axis shared by every series that points at it: stored once, however many use it.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeBase {
    pub id: TimeBaseId,
    pub name: String,
    pub len: u64,
    pub kind: TimeKind,
    pub quantity: Quantity,
    pub unit: Unit,
    pub confidence: Confidence,
    /// Whether a sample without a value is only left out: a line then goes on to the next that has
    /// one, instead of having a gap there.
    pub sparse: bool,
    /// Why the reader decided as it did, for the info panel.
    pub note: Option<String>,
    /// Which source reads it (see [`SeriesInfo::source`]).
    pub source: u16,
    /// What the file said before the user overrode it.
    pub original: Option<Box<TimeBase>>,
}

impl TimeBase {
    pub fn uniform(id: TimeBaseId, name: &str, len: u64, start: f64, step: f64) -> TimeBase {
        TimeBase {
            id,
            name: name.to_owned(),
            len,
            kind: TimeKind::Uniform { start, step },
            quantity: Quantity::Time,
            unit: Unit::from_raw("s"),
            confidence: Confidence::Certain,
            sparse: false,
            note: None,
            source: 0,
            original: None,
        }
    }

    /// The sample index, flagged so the user is asked to supply a real time.
    pub fn index(id: TimeBaseId, name: &str, len: u64, note: &str) -> TimeBase {
        TimeBase {
            id,
            name: name.to_owned(),
            len,
            kind: TimeKind::Uniform { start: 0.0, step: 1.0 },
            quantity: Quantity::Index,
            unit: Unit::none(),
            confidence: Confidence::Unknown,
            sparse: false,
            note: Some(note.to_owned()),
            source: 0,
            original: None,
        }
    }
}

/// Value → text, for enumerations (MDF value-to-text conversions, DBC value tables).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ValueTable {
    /// (low, high, text): a raw value in low..=high reads as text. low == high for a point. One
    /// that is the end of a range and the beginning of another is in the latter.
    pub entries: Vec<(f64, f64, String)>,
    pub default: Option<String>,
}

impl ValueTable {
    pub fn lookup(&self, raw: f64) -> Option<&str> {
        let within = |&&(lo, hi, _): &&(f64, f64, String)| raw >= lo && (raw < hi || raw == lo);
        let at_end = |&&(_, hi, _): &&(f64, f64, String)| raw == hi;
        self.entries
            .iter()
            .find(within)
            .or_else(|| self.entries.iter().find(at_end))
            .map(|(_, _, t)| t.as_str())
            .or(self.default.as_deref())
    }
}

/// One time series as listed in the tree.
#[derive(Clone, Debug, PartialEq)]
pub struct SeriesInfo {
    pub id: SeriesId,
    pub name: String,
    pub group: Option<GroupId>,
    pub dtype: DType,
    pub len: u64,
    pub time_base: TimeBaseId,
    pub unit: Unit,
    pub comment: Option<String>,
    /// Another name the file has for it, to be shown before its own.
    pub alias: Option<String>,
    /// How raw file values became these values ("linear: 0.1 * x + 0", "DBC signal", …).
    pub conversion: Option<String>,
    pub value_table: Option<ValueTable>,
    /// Composition parent (`CAN_DataFrame` for `CAN_DataFrame.ID`) and children.
    pub parent: Option<SeriesId>,
    pub children: Vec<SeriesId>,
    /// The series is the x of its group (MDF master); still listed, still plottable.
    pub is_master: bool,
    /// Some samples may be invalid (MDF invalidation bits, Parquet nulls).
    pub has_invalidation: bool,
    pub metadata: Metadata,
    /// Which of the handle's sources reads it: 0 is the file; overlays (DBC) add more.
    pub source: u16,
}

impl SeriesInfo {
    pub fn new(id: SeriesId, name: &str, dtype: DType, len: u64, time_base: TimeBaseId) -> Self {
        SeriesInfo {
            id,
            name: name.to_owned(),
            group: None,
            dtype,
            len,
            time_base,
            unit: Unit::none(),
            comment: None,
            alias: None,
            conversion: None,
            value_table: None,
            parent: None,
            children: Vec::new(),
            is_master: false,
            has_invalidation: false,
            metadata: Metadata::new(),
            source: 0,
        }
    }

    /// The name with its unit, as a legend shows it.
    pub fn label(&self) -> String {
        match self.unit.label() {
            "" => self.name.clone(),
            unit => format!("{} [{unit}]", self.name),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    /// An MDF channel group, a Parquet table.
    Channels,
    /// A bus (CAN channel) holding raw frames.
    Bus,
    /// A decoded message holding signals.
    Message,
    /// Anything else that only organises.
    Folder,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    pub parent: Option<GroupId>,
    pub kind: GroupKind,
    pub comment: Option<String>,
    pub metadata: Metadata,
}

impl Group {
    pub fn new(id: GroupId, name: &str, kind: GroupKind) -> Group {
        Group {
            id,
            name: name.to_owned(),
            parent: None,
            kind,
            comment: None,
            metadata: Metadata::new(),
        }
    }
}

/// Everything known about a file without reading its samples.
#[derive(Clone, Debug, PartialEq)]
pub struct Dataset {
    pub origin: Origin,
    /// Absolute start of the recording, nanoseconds since the Unix epoch (UTC).
    pub start_time_ns: Option<i64>,
    pub metadata: Metadata,
    pub groups: Vec<Group>,
    pub time_bases: Vec<TimeBase>,
    pub series: Vec<SeriesInfo>,
    /// Problems that did not stop the file from opening (a bad channel, an odd header key).
    pub warnings: Vec<String>,
}

impl Dataset {
    pub fn new(origin: Origin) -> Dataset {
        Dataset {
            origin,
            start_time_ns: None,
            metadata: Metadata::new(),
            groups: Vec::new(),
            time_bases: Vec::new(),
            series: Vec::new(),
            warnings: Vec::new(),
        }
    }

    pub fn series(&self, id: SeriesId) -> Option<&SeriesInfo> {
        self.series.get(id.0 as usize).filter(|s| s.id == id)
    }

    pub fn time_base(&self, id: TimeBaseId) -> Option<&TimeBase> {
        self.time_bases.get(id.0 as usize).filter(|t| t.id == id)
    }

    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.get(id.0 as usize).filter(|g| g.id == id)
    }

    /// Whether its groups say something of its series: an HDF5 file's do, and the channel groups of an
    /// MDF file, the partitions of an RPC III file and the messages a DBC decodes. The one group that
    /// all series of a table are in does not.
    pub fn is_hierarchical(&self) -> bool {
        self.groups.len() > 1 || self.groups.iter().any(|g| g.kind == GroupKind::Folder)
    }

    pub fn add_group(&mut self, name: &str, kind: GroupKind, parent: Option<GroupId>) -> GroupId {
        let id = GroupId(self.groups.len() as u32);
        let mut g = Group::new(id, name, kind);
        g.parent = parent;
        self.groups.push(g);
        id
    }

    /// Append a time base, fixing up its id.
    pub fn add_time_base(&mut self, mut tb: TimeBase) -> TimeBaseId {
        let id = TimeBaseId(self.time_bases.len() as u32);
        tb.id = id;
        self.time_bases.push(tb);
        id
    }

    /// Append a series, fixing up its id and its parent's child list.
    pub fn add_series(&mut self, mut s: SeriesInfo) -> SeriesId {
        let id = SeriesId(self.series.len() as u32);
        s.id = id;
        if let Some(parent) = s.parent {
            if let Some(p) = self.series.get_mut(parent.0 as usize) {
                p.children.push(id);
            }
        }
        self.series.push(s);
        id
    }

    /// How many series use a time base.
    pub fn users_of(&self, tb: TimeBaseId) -> usize {
        self.series.iter().filter(|s| s.time_base == tb).count()
    }

    /// Series that could serve as the x of `tb`: numeric, the same length, in the same
    /// dataset. Used when the user picks a time column.
    pub fn time_candidates(&self, tb: TimeBaseId) -> Vec<SeriesId> {
        let Some(t) = self.time_base(tb) else { return Vec::new() };
        self.series
            .iter()
            .filter(|s| s.len == t.len && s.dtype.is_numeric() && s.time_base == tb)
            .map(|s| s.id)
            .collect()
    }

    /// Series that could count the samples of `tb`: those of [`Dataset::time_candidates`] that are
    /// integers, one that is called an index first.
    pub fn index_candidates(&self, tb: TimeBaseId) -> Vec<SeriesId> {
        let of = |id: &SeriesId| self.series(*id);
        let mut all = self.time_candidates(tb);
        all.retain(|id| of(id).is_some_and(|s| s.dtype.is_integer()));
        all.sort_by_key(|id| !self.is_called_index(*id));
        all
    }

    /// Whether a series is called an index, as pandas does it for one that has no name.
    pub fn is_called_index(&self, id: SeriesId) -> bool {
        let name = |s: &SeriesInfo| {
            ["index", "__index_level_0__"].iter().any(|n| s.name.eq_ignore_ascii_case(n))
        };
        self.series(id).is_some_and(name)
    }

    /// Sanity checks every reader's output must pass; used by tests of all formats.
    pub fn validate(&self) -> Result<(), String> {
        for (i, s) in self.series.iter().enumerate() {
            if s.id.0 as usize != i {
                return Err(format!("series {i} has id {}", s.id.0));
            }
            let tb = self
                .time_base(s.time_base)
                .ok_or_else(|| format!("series {} points at missing time base", s.name))?;
            if tb.len != s.len {
                return Err(format!(
                    "series {} has {} samples but its time base {} has {}",
                    s.name, s.len, tb.name, tb.len
                ));
            }
            if let Some(g) = s.group {
                self.group(g).ok_or_else(|| format!("series {} in missing group", s.name))?;
            }
            for c in &s.children {
                let child = self.series(*c).ok_or("dangling child")?;
                if child.parent != Some(s.id) {
                    return Err(format!("child {} does not name parent {}", child.name, s.name));
                }
            }
        }
        for (i, t) in self.time_bases.iter().enumerate() {
            if t.id.0 as usize != i {
                return Err(format!("time base {i} has id {}", t.id.0));
            }
            if let Some(sid) = t.kind.series() {
                let s = self.series(sid).ok_or("time base names a missing series")?;
                if s.len != t.len {
                    return Err(format!("time series {} length differs from {}", s.name, t.name));
                }
            }
        }
        for (i, g) in self.groups.iter().enumerate() {
            if g.id.0 as usize != i {
                return Err(format!("group {i} has id {}", g.id.0));
            }
        }
        Ok(())
    }
}
