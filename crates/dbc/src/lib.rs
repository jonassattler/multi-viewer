//! CAN databases (DBC files) and decoding CAN / CAN FD frames with them.
//!
//! ```no_run
//! let db = dbc::Database::from_bytes(&std::fs::read("vehicle.dbc").unwrap()).unwrap();
//! if let Some(msg) = db.find(0x100, false, dbc::Match::Exact) {
//!     for (sig, value) in msg.signals.iter().zip(msg.decode(&[0x20, 0x03, 0, 0, 0, 0, 0, 0])) {
//!         println!("{} = {value:?} {}", sig.name, sig.unit);
//!     }
//! }
//! ```
//!
//! The parser accepts what real files contain: UTF-8 or Windows-1252 text, statements in any
//! order, unknown sections, and mistakes. A statement it cannot read is skipped with a
//! warning instead of failing the whole file.

mod parse;

use std::collections::BTreeMap;

pub use parse::parse;

/// A parsed DBC file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Database {
    pub version: String,
    pub nodes: Vec<Node>,
    pub messages: Vec<Message>,
    /// Named value tables (`VAL_TABLE_`).
    pub value_tables: BTreeMap<String, Vec<(i64, String)>>,
    pub comment: Option<String>,
    /// Attribute definitions (`BA_DEF_`) by name.
    pub attribute_defs: BTreeMap<String, AttributeDef>,
    /// Database-level attribute values (`BA_ "name" value;`).
    pub attributes: BTreeMap<String, AttrValue>,
    /// Statements that could not be read, with their line.
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub comment: Option<String>,
    pub attributes: BTreeMap<String, AttrValue>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    /// The identifier without the extended-frame flag (11 or 29 bits).
    pub id: u32,
    pub extended: bool,
    pub name: String,
    /// Payload length in bytes (up to 64 for CAN FD).
    pub size: u32,
    pub transmitter: String,
    pub signals: Vec<Signal>,
    pub comment: Option<String>,
    pub attributes: BTreeMap<String, AttrValue>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByteOrder {
    /// Intel: the start bit is the least significant bit.
    LittleEndian,
    /// Motorola: the start bit is the most significant bit, numbered as in the DBC
    /// ("sawtooth": bit 7 of byte 0 is followed by bit 0 of byte 0, then bit 15...).
    BigEndian,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    Integer,
    /// `SIG_VALTYPE_ ... : 1`: the 32 bits are an IEEE 754 float.
    Float32,
    /// `SIG_VALTYPE_ ... : 2`: the 64 bits are an IEEE 754 double.
    Float64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Multiplex {
    None,
    /// `M`: selects which multiplexed signals a frame holds.
    Multiplexor,
    /// `m<k>`: present when the multiplexor has the value k.
    Multiplexed(u64),
    /// `m<k>M`: multiplexed itself, and a multiplexor of others (extended multiplexing).
    MultiplexedMultiplexor(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Signal {
    pub name: String,
    pub start_bit: u32,
    pub size: u32,
    pub byte_order: ByteOrder,
    pub signed: bool,
    pub value_type: ValueType,
    pub factor: f64,
    pub offset: f64,
    pub min: f64,
    pub max: f64,
    pub unit: String,
    pub receivers: Vec<String>,
    pub multiplex: Multiplex,
    /// Extended multiplexing (`SG_MUL_VAL_`): the multiplexor's name and the raw value ranges
    /// (inclusive) for which this signal is present.
    pub mux_ranges: Option<(String, Vec<(u64, u64)>)>,
    /// Raw value → text (`VAL_`).
    pub value_table: Vec<(i64, String)>,
    pub comment: Option<String>,
    pub attributes: BTreeMap<String, AttrValue>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AttrValue {
    Int(i64),
    Float(f64),
    Text(String),
}

impl AttrValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            AttrValue::Int(i) => Some(*i as f64),
            AttrValue::Float(f) => Some(*f),
            AttrValue::Text(t) => t.trim().parse().ok(),
        }
    }
}

impl std::fmt::Display for AttrValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AttrValue::Int(i) => write!(f, "{i}"),
            AttrValue::Float(x) => write!(f, "{x}"),
            AttrValue::Text(t) => f.write_str(t),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttrScope {
    Database,
    Node,
    Message,
    Signal,
    EnvVar,
    Relation,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AttrKind {
    Int(i64, i64),
    Hex(i64, i64),
    Float(f64, f64),
    String,
    Enum(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttributeDef {
    pub scope: AttrScope,
    pub kind: AttrKind,
    pub default: Option<AttrValue>,
}

#[derive(Debug)]
pub enum Error {
    /// Nothing in the text looks like a DBC file.
    NotDbc(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotDbc(m) => write!(f, "not a DBC file: {m}"),
        }
    }
}

impl std::error::Error for Error {}

/// How frame identifiers are matched to messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    /// The identifier and frame format must be the same.
    Exact,
    /// SAE J1939: extended frames match on the parameter group number, ignoring priority,
    /// source address and (for PDU1 groups) destination address.
    J1939,
}

/// The parameter group number of a 29-bit J1939 identifier.
pub fn j1939_pgn(id: u32) -> u32 {
    let pgn = (id >> 8) & 0x3_FFFF;
    let pf = (pgn >> 8) & 0xFF;
    if pf < 240 {
        pgn & 0x3_FF00
    } else {
        pgn
    }
}

impl Database {
    /// Parse a DBC file's bytes: UTF-8 (with or without BOM), else Windows-1252.
    pub fn from_bytes(bytes: &[u8]) -> Result<Database, Error> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let text = match std::str::from_utf8(bytes) {
            Ok(s) => std::borrow::Cow::Borrowed(s),
            Err(_) => encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0,
        };
        parse(&text)
    }

    /// Whether the file says it describes SAE J1939: `BA_ "ProtocolType" "J1939";`, or
    /// messages of frame format `J1939PG`.
    pub fn is_j1939(&self) -> bool {
        self.attribute("ProtocolType")
            .is_some_and(|v| v.to_string().trim().eq_ignore_ascii_case("J1939"))
            || self.messages.iter().any(|m| self.is_j1939_message(m))
    }

    /// A database attribute, or its default.
    pub fn attribute(&self, name: &str) -> Option<&AttrValue> {
        self.attributes
            .get(name)
            .or_else(|| self.attribute_defs.get(name).and_then(|d| d.default.as_ref()))
    }

    /// The message for a frame.
    pub fn find(&self, id: u32, extended: bool, mode: Match) -> Option<&Message> {
        self.find_index(id, extended, mode).map(|i| &self.messages[i])
    }

    pub fn find_index(&self, id: u32, extended: bool, mode: Match) -> Option<usize> {
        if let Some(i) = self.messages.iter().position(|m| m.id == id && m.extended == extended) {
            return Some(i);
        }
        if mode == Match::J1939 && extended {
            let pgn = j1939_pgn(id);
            return self.messages.iter().position(|m| m.extended && j1939_pgn(m.id) == pgn);
        }
        None
    }

    /// A message attribute with the database's default for it; enumeration values are given
    /// as their names.
    pub fn message_attribute(&self, msg: &Message, name: &str) -> Option<AttrValue> {
        let v = msg
            .attributes
            .get(name)
            .or_else(|| self.attribute_defs.get(name).and_then(|d| d.default.as_ref()))?;
        Some(self.resolve_enum(name, v))
    }

    pub fn signal_attribute(&self, sig: &Signal, name: &str) -> Option<AttrValue> {
        let v = sig
            .attributes
            .get(name)
            .or_else(|| self.attribute_defs.get(name).and_then(|d| d.default.as_ref()))?;
        Some(self.resolve_enum(name, v))
    }

    fn resolve_enum(&self, name: &str, v: &AttrValue) -> AttrValue {
        if let (Some(AttrKind::Enum(names)), AttrValue::Int(i)) =
            (self.attribute_defs.get(name).map(|d| &d.kind), v)
        {
            if let Some(n) = usize::try_from(*i).ok().and_then(|i| names.get(i)) {
                return AttrValue::Text(n.clone());
            }
        }
        v.clone()
    }

    /// The message's cycle time in milliseconds (`GenMsgCycleTime`), if set.
    pub fn cycle_time_ms(&self, msg: &Message) -> Option<f64> {
        self.message_attribute(msg, "GenMsgCycleTime").and_then(|v| v.as_f64()).filter(|&v| v > 0.0)
    }

    /// Whether the message is sent as a CAN FD frame, as its `VFrameFormat` says. Length alone
    /// does not tell: messages longer than 8 bytes are also reassembled from classic frames by
    /// transport protocols (ISO-TP, J1939 TP).
    pub fn is_fd(&self, msg: &Message) -> bool {
        self.message_attribute(msg, "VFrameFormat").is_some_and(|v| v.to_string().contains("FD"))
    }

    /// The message's `VFrameFormat` is `J1939PG`.
    pub fn is_j1939_message(&self, msg: &Message) -> bool {
        self.message_attribute(msg, "VFrameFormat").is_some_and(|v| v.to_string() == "J1939PG")
    }
}

impl Signal {
    /// The signal's bits as an unsigned number, or `None` if the payload is too short (or the
    /// signal's size is not 1–64 bits).
    pub fn raw_bits(&self, data: &[u8]) -> Option<u64> {
        if !(1..=64).contains(&self.size) {
            return None;
        }
        let size = self.size as usize;
        let mask = if size == 64 { u64::MAX } else { (1u64 << size) - 1 };
        match self.byte_order {
            ByteOrder::LittleEndian => {
                let start = self.start_bit as usize;
                let first = start / 8;
                let last = (start + size - 1) / 8;
                let bytes = data.get(first..=last)?;
                let acc = bytes.iter().rev().fold(0u128, |a, &b| (a << 8) | b as u128);
                Some((acc >> (start % 8)) as u64 & mask)
            }
            ByteOrder::BigEndian => {
                // Position of the most significant bit when bits are numbered from the most
                // significant bit of byte 0 onwards.
                let s = self.start_bit as usize;
                let pos = (s / 8) * 8 + (7 - s % 8);
                let last = pos + size - 1;
                let (first_byte, last_byte) = (pos / 8, last / 8);
                let bytes = data.get(first_byte..=last_byte)?;
                let acc = bytes.iter().fold(0u128, |a, &b| (a << 8) | b as u128);
                let total = 8 * bytes.len();
                let shift = total - (pos - 8 * first_byte) - size;
                Some((acc >> shift) as u64 & mask)
            }
        }
    }

    /// The raw value: an integer (sign-extended when signed) or a float, before scaling.
    pub fn raw(&self, data: &[u8]) -> Option<f64> {
        let bits = self.raw_bits(data)?;
        Some(match self.value_type {
            ValueType::Float32 if self.size == 32 => f32::from_bits(bits as u32) as f64,
            ValueType::Float64 if self.size == 64 => f64::from_bits(bits),
            _ if self.signed => {
                let shift = 64 - self.size;
                (((bits << shift) as i64) >> shift) as f64
            }
            _ => bits as f64,
        })
    }

    /// The physical value: raw × factor + offset.
    pub fn decode(&self, data: &[u8]) -> Option<f64> {
        self.raw(data).map(|r| r * self.factor + self.offset)
    }

    /// The text of a raw value in the signal's value table.
    pub fn value_text(&self, raw: f64) -> Option<&str> {
        self.value_table.iter().find(|(v, _)| *v as f64 == raw).map(|(_, t)| t.as_str())
    }

    /// Write `bits` (the raw value's low `size` bits) into `data`: the inverse of
    /// [`Signal::raw_bits`], for tests and tools.
    pub fn encode_bits(&self, data: &mut [u8], bits: u64) {
        let size = self.size as usize;
        for i in 0..size {
            let bit = (bits >> i) & 1;
            let abs = match self.byte_order {
                ByteOrder::LittleEndian => self.start_bit as usize + i,
                ByteOrder::BigEndian => {
                    // Bit i counted from the least significant end, at msb-first position:
                    let s = self.start_bit as usize;
                    let pos = (s / 8) * 8 + (7 - s % 8) + (size - 1 - i);
                    (pos / 8) * 8 + (7 - pos % 8)
                }
            };
            if let Some(b) = data.get_mut(abs / 8) {
                *b = (*b & !(1 << (abs % 8))) | ((bit as u8) << (abs % 8));
            }
        }
    }
}

impl Message {
    /// The multiplexor (`M`) signal, for simple multiplexing.
    pub fn multiplexor(&self) -> Option<usize> {
        self.signals.iter().position(|s| s.multiplex == Multiplex::Multiplexor).or_else(|| {
            self.signals
                .iter()
                .position(|s| matches!(s.multiplex, Multiplex::MultiplexedMultiplexor(_)))
        })
    }

    /// Whether signal `i` is in a frame with this payload (multiplexing; payload length).
    pub fn is_present(&self, i: usize, data: &[u8]) -> bool {
        self.present(i, data, 0)
    }

    fn present(&self, i: usize, data: &[u8], depth: u32) -> bool {
        let Some(sig) = self.signals.get(i) else { return false };
        if depth > 16 || sig.raw_bits(data).is_none() {
            return false;
        }
        if let Some((switch, ranges)) = &sig.mux_ranges {
            let Some(j) = self.signals.iter().position(|s| &s.name == switch) else {
                return false;
            };
            if j == i || !self.present(j, data, depth + 1) {
                return false;
            }
            let v = self.signals[j].raw_bits(data).unwrap_or(0);
            return ranges.iter().any(|&(lo, hi)| (lo..=hi).contains(&v));
        }
        match sig.multiplex {
            Multiplex::Multiplexed(k) | Multiplex::MultiplexedMultiplexor(k) => {
                // Simple multiplexing: the one multiplexor that is not itself this signal.
                let switch = self
                    .signals
                    .iter()
                    .position(|s| s.multiplex == Multiplex::Multiplexor)
                    .filter(|&j| j != i);
                match switch {
                    Some(j) if self.present(j, data, depth + 1) => {
                        self.signals[j].raw_bits(data) == Some(k)
                    }
                    _ => false,
                }
            }
            _ => true,
        }
    }

    /// Every signal's physical value in a frame; `None` for signals not in it.
    pub fn decode(&self, data: &[u8]) -> Vec<Option<f64>> {
        (0..self.signals.len())
            .map(|i| if self.is_present(i, data) { self.signals[i].decode(data) } else { None })
            .collect()
    }

    /// The identifier as written in a DBC file (bit 31 set for extended frames).
    pub fn dbc_id(&self) -> u32 {
        if self.extended {
            self.id | 0x8000_0000
        } else {
            self.id
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(start: u32, size: u32, order: ByteOrder, signed: bool) -> Signal {
        Signal {
            name: "s".into(),
            start_bit: start,
            size,
            byte_order: order,
            signed,
            value_type: ValueType::Integer,
            factor: 1.0,
            offset: 0.0,
            min: 0.0,
            max: 0.0,
            unit: String::new(),
            receivers: Vec::new(),
            multiplex: Multiplex::None,
            mux_ranges: None,
            value_table: Vec::new(),
            comment: None,
            attributes: BTreeMap::new(),
        }
    }

    #[test]
    fn intel_and_motorola_layouts() {
        let data = [0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0];
        assert_eq!(sig(0, 16, ByteOrder::LittleEndian, false).raw_bits(&data), Some(0x3412));
        assert_eq!(sig(4, 8, ByteOrder::LittleEndian, false).raw_bits(&data), Some(0x41));
        // Motorola 16 bits starting at bit 7 (MSB of byte 0): bytes 0 and 1 big-endian.
        assert_eq!(sig(7, 16, ByteOrder::BigEndian, false).raw_bits(&data), Some(0x1234));
        // Motorola 12 bits starting at bit 3: low nibble of byte 0, then byte 1.
        assert_eq!(sig(3, 12, ByteOrder::BigEndian, false).raw_bits(&data), Some(0x234));
        assert_eq!(
            sig(7, 64, ByteOrder::BigEndian, false).raw_bits(&data),
            Some(0x1234_5678_9ABC_DEF0)
        );
        assert_eq!(
            sig(0, 64, ByteOrder::LittleEndian, false).raw_bits(&data),
            Some(0xF0DE_BC9A_7856_3412)
        );
        assert_eq!(
            sig(60, 8, ByteOrder::LittleEndian, false).raw_bits(&data),
            None,
            "past the end"
        );
        let s = sig(0, 8, ByteOrder::LittleEndian, true);
        assert_eq!(s.raw(&[0xFF]), Some(-1.0));
    }

    #[test]
    fn encode_inverts_decode() {
        for order in [ByteOrder::LittleEndian, ByteOrder::BigEndian] {
            for size in 1..=64 {
                for start in [0, 3, 7, 8, 13, 63] {
                    let s = sig(start, size, order, false);
                    let mut data = [0u8; 24];
                    let v = 0xA5A5_5A5A_F0F0_0F0Fu64
                        & if size == 64 { u64::MAX } else { (1 << size) - 1 };
                    s.encode_bits(&mut data, v);
                    if s.raw_bits(&data).is_some() {
                        assert_eq!(s.raw_bits(&data), Some(v), "{order:?} {start}|{size}");
                    }
                }
            }
        }
    }

    #[test]
    fn j1939_numbers() {
        assert_eq!(j1939_pgn(0x18FEF100), 0xFEF1);
        // PDU1: the destination address is not part of the group number.
        assert_eq!(j1939_pgn(0x18EA0017), 0xEA00);
        assert_eq!(j1939_pgn(0x0CF00400), 0xF004);
    }
}
