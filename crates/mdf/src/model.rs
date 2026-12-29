//! What an MDF file describes, independent of its version.

use std::sync::Arc;

use crate::conversion::Conversion;
use crate::text::Encoding;

/// The format version from the ID block, e.g. 4.10 is `major 4, minor 10`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
}

impl Version {
    pub fn is_v4(&self) -> bool {
        self.major >= 4
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{:02}", self.major, self.minor)
    }
}

/// The header block: when and by whom the file was recorded.
#[derive(Clone, Debug, Default)]
pub struct Header {
    /// Start of the recording in nanoseconds since 1970-01-01 UTC (local time when
    /// `local_time` is set, because then the file does not know its offset).
    pub start_time_ns: Option<i64>,
    pub tz_offset_min: Option<i16>,
    pub dst_offset_min: Option<i16>,
    pub local_time: bool,
    pub start_angle_rad: Option<f64>,
    pub start_distance_m: Option<f64>,
    pub comment: String,
    /// Author, project, subject, and the named entries of the header's XML.
    pub properties: Vec<(String, String)>,
}

/// Where a channel or group was acquired from (MDF 4 SI block, MDF 3 CE block).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceInfo {
    pub name: String,
    pub path: String,
    pub comment: String,
    pub kind: SourceKind,
    pub bus: BusType,
    pub simulated: bool,
    pub properties: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceKind {
    #[default]
    Other,
    Ecu,
    Bus,
    Io,
    Tool,
    User,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BusType {
    #[default]
    None,
    Other,
    Can,
    Lin,
    Most,
    FlexRay,
    KLine,
    Ethernet,
    Usb,
}

impl BusType {
    pub fn name(self) -> &'static str {
        match self {
            BusType::None => "none",
            BusType::Other => "other",
            BusType::Can => "CAN",
            BusType::Lin => "LIN",
            BusType::Most => "MOST",
            BusType::FlexRay => "FlexRay",
            BusType::KLine => "K-Line",
            BusType::Ethernet => "Ethernet",
            BusType::Usb => "USB",
        }
    }
}

/// One channel group: a set of channels sampled together, with one record per sample.
#[derive(Clone, Debug)]
pub struct Group {
    /// Index of the data group holding this group's records.
    pub data_group: usize,
    pub record_id: u64,
    /// The acquisition name (MDF 4) or, for MDF 3, empty.
    pub name: String,
    pub comment: String,
    pub properties: Vec<(String, String)>,
    pub source: Option<SourceInfo>,
    /// Number of records as stated by the file (corrected for unfinalised files).
    pub cycles: u64,
    pub channels: Vec<Channel>,
    /// The index of the master (time, angle, …) channel in `channels`.
    pub master: Option<usize>,
    /// MDF 4.2 remote master: the group whose master this group uses.
    pub remote_master: Option<usize>,
    pub flags: u16,
    pub path_separator: Option<char>,
    pub(crate) layout: Layout,
}

impl Group {
    /// Holds the variable-length values of another group's VLSD channel, not samples.
    pub fn is_vlsd(&self) -> bool {
        self.flags & 1 != 0
    }

    /// Records bus events (MDF 4.1 bus logging).
    pub fn is_bus_event(&self) -> bool {
        self.flags & 0b110 != 0
    }

    /// The bytes of one record after the record ID: data bytes, then invalidation bytes.
    pub fn record_size(&self) -> usize {
        self.layout.data_bytes as usize + self.layout.inval_bytes as usize
    }

    pub fn data_bytes(&self) -> u32 {
        self.layout.data_bytes
    }

    pub fn invalidation_bytes(&self) -> u32 {
        self.layout.inval_bytes
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Layout {
    /// Bytes of the record ID in front of each record (MDF 3: also behind it when `id_after`).
    pub rec_id_size: u8,
    pub id_after: bool,
    pub data_bytes: u32,
    pub inval_bytes: u32,
}

/// What a channel is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelKind {
    /// A value stored in the record.
    Value,
    /// Variable length: the record holds an offset into signal data.
    Vlsd,
    Master,
    /// Master computed from the record index (no bytes in the record).
    VirtualMaster,
    Sync,
    /// Maximum length data: the length comes from another channel.
    Mlsd,
    /// Value computed from the record index.
    VirtualData,
    Other(u8),
}

impl ChannelKind {
    pub fn is_master(self) -> bool {
        matches!(self, ChannelKind::Master | ChannelKind::VirtualMaster)
    }
}

/// What the master axis measures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SyncKind {
    #[default]
    None,
    Time,
    Angle,
    Distance,
    Index,
    Other(u8),
}

/// How a channel's raw bytes are encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataType {
    UInt {
        big_endian: bool,
    },
    Int {
        big_endian: bool,
    },
    Float {
        big_endian: bool,
    },
    Text(Encoding),
    Bytes,
    MimeSample,
    MimeStream,
    CanOpenDate,
    CanOpenTime,
    Complex {
        big_endian: bool,
    },
    /// MDF 3 VAX floating point and anything unknown: not readable.
    Unsupported(u16),
}

impl DataType {
    pub fn is_numeric(self) -> bool {
        matches!(self, DataType::UInt { .. } | DataType::Int { .. } | DataType::Float { .. })
    }

    pub fn is_integer(self) -> bool {
        matches!(self, DataType::UInt { .. } | DataType::Int { .. })
    }

    pub fn name(self) -> String {
        let order = |be: bool| if be { "BE" } else { "LE" };
        match self {
            DataType::UInt { big_endian } => format!("unsigned integer {}", order(big_endian)),
            DataType::Int { big_endian } => format!("signed integer {}", order(big_endian)),
            DataType::Float { big_endian } => format!("IEEE 754 float {}", order(big_endian)),
            DataType::Text(e) => format!("string ({})", e.name()),
            DataType::Bytes => "byte array".into(),
            DataType::MimeSample => "MIME sample".into(),
            DataType::MimeStream => "MIME stream".into(),
            DataType::CanOpenDate => "CANopen date".into(),
            DataType::CanOpenTime => "CANopen time".into(),
            DataType::Complex { big_endian } => format!("complex {}", order(big_endian)),
            DataType::Unsupported(t) => format!("unsupported data type {t}"),
        }
    }
}

/// A channel: one quantity in each record of its group.
#[derive(Clone, Debug)]
pub struct Channel {
    pub name: String,
    pub unit: String,
    pub comment: String,
    /// MDF 3 display name, MDF 4 alternative names from the XML comment.
    pub display_name: Option<String>,
    pub properties: Vec<(String, String)>,
    pub kind: ChannelKind,
    pub sync: SyncKind,
    pub data_type: DataType,
    /// Position of the value within the record's data bytes.
    pub byte_offset: u32,
    pub bit_offset: u8,
    pub bit_count: u32,
    pub flags: u32,
    /// Bit within the record's invalidation bytes; set means the sample is invalid.
    pub invalidation_bit: Option<u32>,
    pub precision: Option<u8>,
    pub value_range: Option<(f64, f64)>,
    pub limits: Option<(f64, f64)>,
    pub limits_ext: Option<(f64, f64)>,
    pub conversion: Option<Arc<Conversion>>,
    pub source: Option<SourceInfo>,
    /// For members of a structure or elements of an array: the composing channel.
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub array: Option<ArrayInfo>,
    pub(crate) storage: Storage,
}

/// The type of the values [`crate::Mdf::read`] returns for a channel (before conversion).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    C32,
    C64,
    /// Fixed or variable length bytes ([`crate::Values::Bytes`] or [`crate::Values::VarBytes`]).
    Bytes,
    Text,
}

impl ValueType {
    pub fn is_numeric(self) -> bool {
        !matches!(self, ValueType::C32 | ValueType::C64 | ValueType::Bytes | ValueType::Text)
    }
}

impl Channel {
    /// What reading this channel returns, or `None` when it cannot be read (an unsupported data
    /// type). Errors in the file (a value outside its record) still show up only on reading.
    pub fn value_type(&self) -> Option<ValueType> {
        if self.is_composed() {
            return Some(ValueType::Bytes);
        }
        if matches!(self.kind, ChannelKind::VirtualMaster | ChannelKind::VirtualData)
            || self.storage == Storage::Virtual
        {
            return Some(ValueType::U64);
        }
        let int = |signed: bool| {
            Some(match (signed, self.bit_count) {
                (false, 0..=8) => ValueType::U8,
                (false, 9..=16) => ValueType::U16,
                (false, 17..=32) => ValueType::U32,
                (false, _) => ValueType::U64,
                (true, 0..=8) => ValueType::I8,
                (true, 9..=16) => ValueType::I16,
                (true, 17..=32) => ValueType::I32,
                (true, _) => ValueType::I64,
            })
        };
        match self.data_type {
            DataType::Text(_) => Some(ValueType::Text),
            DataType::Bytes
            | DataType::MimeSample
            | DataType::MimeStream
            | DataType::CanOpenDate
            | DataType::CanOpenTime => Some(ValueType::Bytes),
            _ if matches!(
                self.storage,
                Storage::SignalData(_) | Storage::VlsdGroup(_) | Storage::Empty
            ) =>
            {
                // Variable-length numbers are not defined; their bytes are what there is.
                Some(ValueType::Bytes)
            }
            DataType::UInt { .. } => int(false),
            DataType::Int { .. } => int(true),
            DataType::Float { .. } => {
                Some(if self.bit_count == 64 { ValueType::F64 } else { ValueType::F32 })
            }
            DataType::Complex { .. } => {
                Some(if self.bit_count == 128 { ValueType::C64 } else { ValueType::C32 })
            }
            DataType::Unsupported(_) => None,
        }
    }

    /// Every sample is invalid (MDF 4 `cn_flags` bit 0).
    pub fn all_invalid(&self) -> bool {
        self.flags & 1 != 0
    }

    /// A structure or array whose parts are separate channels.
    pub fn is_composed(&self) -> bool {
        !self.children.is_empty()
    }

    pub(crate) fn new(name: String) -> Channel {
        Channel {
            name,
            unit: String::new(),
            comment: String::new(),
            display_name: None,
            properties: Vec::new(),
            kind: ChannelKind::Value,
            sync: SyncKind::None,
            data_type: DataType::UInt { big_endian: false },
            byte_offset: 0,
            bit_offset: 0,
            bit_count: 0,
            flags: 0,
            invalidation_bit: None,
            precision: None,
            value_range: None,
            limits: None,
            limits_ext: None,
            conversion: None,
            source: None,
            parent: None,
            children: Vec::new(),
            array: None,
            storage: Storage::Record,
        }
    }
}

/// Where a channel's values come from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Storage {
    Record,
    /// VLSD: the record holds offsets into a signal-data stream starting at this block.
    SignalData(u64),
    /// VLSD: the values are the records of another (VLSD) group of the same data group.
    VlsdGroup(usize),
    /// MLSD: the byte count is the value of this channel of the same group.
    MaxLength(usize),
    /// Computed from the record index.
    Virtual,
    /// Missing signal data (a nil link): every value is empty.
    Empty,
}

/// The shape of a channel array (MDF 4 CA block).
#[derive(Clone, Debug, PartialEq)]
pub struct ArrayInfo {
    pub dims: Vec<u64>,
    /// For an element channel: its index in each dimension. Empty for the array itself.
    pub index: Vec<u64>,
    pub kind: u8,
    pub flags: u32,
    pub byte_offset_base: i32,
    pub inval_bit_base: u32,
    /// Fixed axis values per dimension, when the file has them.
    pub axes: Arc<Vec<Vec<f64>>>,
}

/// An attachment (MDF 4 AT block): embedded bytes or a reference to an external file.
#[derive(Clone, Debug)]
pub struct Attachment {
    pub file_name: String,
    pub mime_type: String,
    pub comment: String,
    pub embedded: bool,
    pub compressed: bool,
    pub md5: Option<[u8; 16]>,
    pub original_size: u64,
    pub(crate) data_offset: u64,
    pub(crate) data_len: u64,
}

/// An event (MDF 4 EV block), e.g. a trigger or a marker.
#[derive(Clone, Debug)]
pub struct Event {
    pub name: String,
    pub comment: String,
    pub kind: u8,
    pub sync: SyncKind,
    pub range_type: u8,
    pub cause: u8,
    /// Position on the sync axis: base × factor.
    pub value: f64,
    pub parent: Option<usize>,
}

/// One entry of the file history (MDF 4 FH block).
#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub time_ns: i64,
    pub comment: String,
    pub properties: Vec<(String, String)>,
}
