//! Reader for ASAM MDF (Measurement Data Format) files, versions 3.x and 4.x.
//!
//! [`Mdf::open`] maps the file and reads its block structure: header, channel groups, channels,
//! conversions, sources, attachments and events. Sample data is read on request, one channel
//! or several of a group at a time, optionally restricted to a range of records. Unsorted data
//! groups are indexed on first use. Nothing in a malformed file makes the reader panic: broken
//! structure is reported in [`Mdf::warnings`], broken data as errors of the channels it affects.
//!
//! ```no_run
//! let mdf = mdf::Mdf::open("drive.mf4")?;
//! for (g, group) in mdf.groups().iter().enumerate() {
//!     for (c, ch) in group.channels.iter().enumerate() {
//!         let samples = mdf.read(g, c, None)?;
//!         println!("{} [{}]: {} samples", ch.name, ch.unit, samples.len());
//!     }
//! }
//! # Ok::<(), mdf::Error>(())
//! ```
//!
//! `SPEC_COVERAGE.md` lists which parts of the standard are read and which tests cover them.

mod bytes;
mod conversion;
mod data;
mod decode;
mod expr;
mod model;
mod text;
mod v3;
mod v4;
pub mod writer;

use std::collections::HashMap;
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

pub use conversion::{Conversion, ConversionKind, Phys, Target, ValueTable};
pub use decode::{Samples, Values};
pub use expr::{parse as parse_formula, Expr};
pub use model::*;
pub use text::{comment_and_properties, parse_xml, Encoding, XmlNode};

use bytes::{slice, FileBytes};
use data::{DgIndex, Reader, RecordSize, Source, Stream, Streams};
use decode::Plan;
use v4::DataGroupInfo;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Format(String),
    #[error("not supported: {0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Whether `head` (the first bytes of a file) is an MDF file.
pub fn sniff(head: &[u8]) -> bool {
    head.starts_with(b"MDF     ") || head.starts_with(b"UnFinMF ")
}

/// Unfinalised-file flags of the ID block: which counts and lengths the writer left unfinished.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unfinalized {
    pub standard: u16,
    pub custom: u16,
}

/// An opened MDF file.
pub struct Mdf {
    src: Source,
    path: Option<PathBuf>,
    version: Version,
    program: String,
    unfinalized: Option<Unfinalized>,
    header: Header,
    groups: Vec<Group>,
    dgs: Vec<DataGroupInfo>,
    attachments: Vec<Attachment>,
    events: Vec<Event>,
    history: Vec<HistoryEntry>,
    warnings: Vec<String>,
    /// Per data group, built on first read: its streams and (unsorted) record index.
    state: Vec<OnceLock<std::result::Result<Arc<DgState>, String>>>,
}

/// The most records of a group that has no bytes for them.
const MAX_WITHOUT_BYTES: u64 = 1 << 28;

/// Attachments that are larger are not read.
const MAX_ATTACHMENT: u64 = 1 << 30;

struct DgState {
    streams: Streams,
    index: Option<DgIndex>,
    warnings: Vec<String>,
}

impl std::fmt::Debug for Mdf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mdf")
            .field("path", &self.path)
            .field("version", &self.version)
            .field("groups", &self.groups.len())
            .finish_non_exhaustive()
    }
}

impl Mdf {
    pub fn open(path: impl AsRef<Path>) -> Result<Mdf> {
        let path = path.as_ref();
        let mut mdf = Mdf::from_storage(FileBytes::Map(mapped::Mapped::open(path)?))?;
        mdf.path = Some(path.to_path_buf());
        mdf.check()?;
        Ok(mdf)
    }

    /// Whether the file is still there as it was when it was opened: what was read of one that
    /// another program has made shorter since is not what was in it.
    pub fn check(&self) -> Result<()> {
        match &self.src.file {
            FileBytes::Map(map) => Ok(map.check()?),
            FileBytes::Owned(_) => Ok(()),
        }
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Mdf> {
        Mdf::from_storage(FileBytes::Owned(bytes))
    }

    fn from_storage(file: FileBytes) -> Result<Mdf> {
        let id = slice(&file, 0, 64, "ID block")
            .map_err(|_| Error::Format("file too short for an MDF ID block".into()))?;
        if !sniff(id) {
            return Err(Error::Format("not an MDF file (no MDF ID block)".into()));
        }
        let unfinished = id.starts_with(b"UnFinMF ");
        let program = Encoding::Latin1.decode(&id[16..24]).trim().to_string();
        let ver_text = Encoding::Latin1.decode(&id[8..16]);
        let mut number = u16::from_le_bytes([id[28], id[29]]);
        if number == 0 {
            // Fall back to the text, e.g. "3.00    ".
            let t: String = ver_text.chars().filter(|c| c.is_ascii_digit()).collect();
            number = t.parse().unwrap_or(0);
        }
        let version = Version { major: number / 100, minor: number % 100 };
        let unfinalized = unfinished.then(|| Unfinalized {
            standard: u16::from_le_bytes([id[60], id[61]]),
            custom: u16::from_le_bytes([id[62], id[63]]),
        });
        let parsed = match version.major {
            4 => v4::parse(&file)?,
            2 | 3 => {
                let big_endian = u16::from_le_bytes([id[24], id[25]]) != 0;
                let code_page = u16::from_le_bytes([id[30], id[31]]);
                let enc = if number >= 330 && code_page != 0 {
                    Encoding::CodePage(code_page)
                } else {
                    Encoding::Latin1
                };
                v3::parse(&file, big_endian, enc)?
            }
            _ => return Err(Error::Unsupported(format!("MDF version {ver_text:?}"))),
        };
        let mut warnings = parsed.warnings;
        let mut groups = parsed.groups;
        for (g, group) in groups.iter_mut().enumerate() {
            // Where there is nothing of a record in the file, that cannot say how many there are.
            if group.layout.data_bytes == 0 && group.cycles > MAX_WITHOUT_BYTES {
                warnings.push(format!(
                    "group {g}: {} records are stated, of which nothing is stored; only the first {MAX_WITHOUT_BYTES} are there",
                    group.cycles
                ));
                group.cycles = MAX_WITHOUT_BYTES;
            }
        }
        if let Some(u) = unfinalized {
            warnings.push(format!(
                "the file was not finalised (flags {:#06x}, custom {:#06x}); counts are recomputed from the data",
                u.standard, u.custom
            ));
        }
        let state = (0..parsed.dgs.len()).map(|_| OnceLock::new()).collect();
        let mut mdf = Mdf {
            src: Source::new(file),
            path: None,
            version,
            program,
            unfinalized,
            header: parsed.header,
            groups,
            dgs: parsed.dgs,
            attachments: parsed.attachments,
            events: parsed.events,
            history: parsed.history,
            warnings,
            state,
        };
        if mdf.unfinalized.is_some() {
            mdf.recount();
        }
        Ok(mdf)
    }

    /// For unfinalised files: take record counts from the data rather than the groups.
    fn recount(&mut self) {
        for g in 0..self.groups.len() {
            if self.groups[g].is_vlsd() {
                continue;
            }
            match self.available(g) {
                Ok(n) if n != self.groups[g].cycles => {
                    self.warnings.push(format!(
                        "group {g}: {} records in the data, {} stated; using the data",
                        n, self.groups[g].cycles
                    ));
                    self.groups[g].cycles = n;
                }
                Ok(_) => {}
                Err(e) => self.warnings.push(format!("group {g}: {e}")),
            }
        }
    }

    pub fn version(&self) -> &Version {
        &self.version
    }

    /// The program that wrote the file, from the ID block.
    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn unfinalized(&self) -> Option<Unfinalized> {
        self.unfinalized
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn attachments(&self) -> &[Attachment] {
        &self.attachments
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }

    /// Problems in the file's structure that were worked around, and from reads so far.
    pub fn warnings(&self) -> Vec<String> {
        let mut w = self.warnings.clone();
        for s in self.state.iter().filter_map(|s| s.get()) {
            match s {
                Ok(st) => w.extend(st.warnings.iter().cloned()),
                Err(e) => w.push(e.clone()),
            }
        }
        w
    }

    /// The comment of a data group.
    pub fn data_group_comment(&self, dg: usize) -> Option<&str> {
        self.dgs.get(dg).map(|d| d.comment.as_str())
    }

    /// Find a channel by name: `(group, channel)` of the first match.
    pub fn find(&self, name: &str) -> Option<(usize, usize)> {
        self.groups
            .iter()
            .enumerate()
            .find_map(|(g, grp)| grp.channels.iter().position(|c| c.name == name).map(|c| (g, c)))
    }

    /// The bytes of an attachment: embedded (inflated if compressed) or read from the
    /// referenced file, relative to this file's directory.
    pub fn attachment_data(&self, i: usize) -> Result<Vec<u8>> {
        let at =
            self.attachments.get(i).ok_or_else(|| Error::Format(format!("no attachment {i}")))?;
        if at.embedded {
            let bytes = slice(&self.src.file, at.data_offset, at.data_len, "attachment")?;
            if at.compressed {
                let mut out = Vec::new();
                flate2::read::ZlibDecoder::new(bytes)
                    .take(at.original_size.min(MAX_ATTACHMENT) + 1)
                    .read_to_end(&mut out)?;
                return Ok(out);
            }
            return Ok(bytes.to_vec());
        }
        let name = at.file_name.strip_prefix("file://").unwrap_or(&at.file_name);
        let p = Path::new(name);
        let full = match (&self.path, p.is_relative()) {
            (Some(own), true) => own.parent().unwrap_or(Path::new(".")).join(p),
            _ => p.to_path_buf(),
        };
        // It may be anything by that name: a device that never ends, or a pipe nobody writes to.
        let is = std::fs::metadata(&full)?;
        if !is.is_file() || is.len() > MAX_ATTACHMENT {
            return Err(Error::Format(format!("{} is no attachment", full.display())));
        }
        let mut out = Vec::new();
        std::fs::File::open(full)?.take(MAX_ATTACHMENT).read_to_end(&mut out)?;
        Ok(out)
    }

    fn group(&self, g: usize) -> Result<&Group> {
        self.groups.get(g).ok_or_else(|| Error::Format(format!("no channel group {g}")))
    }

    fn dg_state(&self, dg: usize) -> Result<Arc<DgState>> {
        let r = self.state[dg]
            .get_or_init(|| self.build_state(dg).map(Arc::new).map_err(|e| e.to_string()));
        r.clone().map_err(Error::Format)
    }

    fn build_state(&self, dg: usize) -> Result<DgState> {
        let info = &self.dgs[dg];
        let mut warnings = Vec::new();
        let streams = match info.v3_len {
            Some(len) => {
                let avail = (self.src.file.len() as u64).saturating_sub(info.data);
                let len = if self.unfinalized.is_some() && info.data != 0 { avail } else { len };
                if len > avail {
                    warnings
                        .push(format!("data group {dg}: data is cut short by the end of the file"));
                }
                if info.data == 0 {
                    Streams::default()
                } else {
                    Streams { data: Stream::raw(info.data, len.min(avail)), ..Default::default() }
                }
            }
            None => {
                let tail = self.unfinalized.is_some_and(|u| u.standard & 0b100 != 0);
                data::v4_streams(&self.src.file, info.data, tail, &mut warnings)?
            }
        };
        let unsorted = info.groups.len() > 1;
        if unsorted && info.rec_id_size == 0 {
            return Err(Error::Format(format!(
                "data group {dg} holds several channel groups but no record IDs"
            )));
        }
        let index = if unsorted {
            let mut sizes = HashMap::new();
            for &g in &info.groups {
                let grp = &self.groups[g];
                let size = if grp.is_vlsd() {
                    RecordSize::Vlsd
                } else {
                    RecordSize::Fixed(grp.record_size() as u64)
                };
                if sizes.insert(grp.record_id, size).is_some() {
                    warnings.push(format!(
                        "data group {dg}: record ID {} is used twice",
                        grp.record_id
                    ));
                }
            }
            let (idx, w) = data::index_unsorted(
                &streams.data,
                &self.src,
                info.rec_id_size,
                info.id_after,
                &sizes,
            );
            warnings.extend(w.map(|w| format!("data group {dg}: {w}")));
            Some(idx)
        } else {
            None
        };
        Ok(DgState { streams, index, warnings })
    }

    /// Records actually present in the data for group `g`.
    pub fn available(&self, g: usize) -> Result<u64> {
        let grp = self.group(g)?;
        let st = self.dg_state(grp.data_group)?;
        if let Some(idx) = &st.index {
            return Ok(if grp.is_vlsd() {
                idx.vlsd.get(&grp.record_id).map_or(0, |v| v.positions.len() as u64)
            } else {
                idx.records.get(&grp.record_id).map_or(0, |v| v.len() as u64)
            });
        }
        let stride =
            if st.streams.column { grp.layout.data_bytes as u64 } else { self.stride(grp) };
        if stride == 0 {
            return Ok(grp.cycles);
        }
        Ok(st.streams.data.len / stride)
    }

    fn stride(&self, grp: &Group) -> u64 {
        let l = &grp.layout;
        let ids = l.rec_id_size as u64 * if l.id_after { 2 } else { 1 };
        ids + l.data_bytes as u64 + l.inval_bytes as u64
    }

    /// Read one channel; `range` selects records (default: all).
    pub fn read(&self, g: usize, c: usize, range: Option<Range<u64>>) -> Result<Samples> {
        self.read_many(g, &[c], range).pop().expect("one result per channel")
    }

    /// Read several channels of one group in a single pass over its records.
    pub fn read_many(
        &self,
        g: usize,
        channels: &[usize],
        range: Option<Range<u64>>,
    ) -> Vec<Result<Samples>> {
        match self.read_pass(g, channels, range) {
            Ok(v) => v,
            Err(e) => {
                let msg = e.to_string();
                channels.iter().map(|_| Err(Error::Format(msg.clone()))).collect()
            }
        }
    }

    fn read_pass(
        &self,
        g: usize,
        channels: &[usize],
        range: Option<Range<u64>>,
    ) -> Result<Vec<Result<Samples>>> {
        let grp = self.group(g)?;
        if grp.is_vlsd() {
            return Err(Error::Format(format!(
                "group {g} holds VLSD data of another group, not samples"
            )));
        }
        let st = self.dg_state(grp.data_group)?;
        let count = grp.cycles.min(self.available(g)?);
        let range = range.unwrap_or(0..count);
        if range.start > range.end || range.end > count {
            return Err(Error::Format(format!(
                "records {range:?} requested, group {g} has {count}"
            )));
        }
        let n = (range.end - range.start) as usize;
        let rec_len = grp.record_size();

        // A plan per channel; channels that cannot be read get their error now.
        let mut plans: Vec<Result<Plan>> = Vec::new();
        for &c in channels {
            let r = grp
                .channels
                .get(c)
                .ok_or_else(|| Error::Format(format!("no channel {c} in group {g}")))
                .and_then(|ch| Plan::for_channel(ch, rec_len, span(ch)));
            plans.push(r);
        }
        let mut sinks: Vec<Option<decode::Values>> =
            plans.iter().map(|p| p.as_ref().ok().map(|p| p.sink(n))).collect();
        let inval_of = |c: usize| -> Option<(usize, u8)> {
            let ch = &grp.channels[c];
            let bit = ch.invalidation_bit?;
            if grp.layout.inval_bytes == 0 {
                return None;
            }
            let byte = grp.layout.data_bytes as usize + bit as usize / 8;
            (byte < rec_len).then_some((byte, 1u8 << (bit % 8)))
        };
        let invals: Vec<Option<(usize, u8)>> = channels
            .iter()
            .map(|&c| if c < grp.channels.len() { inval_of(c) } else { None })
            .collect();
        let mut invalid: Vec<Option<Vec<bool>>> =
            invals.iter().map(|i| i.map(|_| Vec::with_capacity(n.min(1 << 24)))).collect();

        let needs_records = plans.iter().any(|p| matches!(p, Ok(p) if !matches!(p, Plan::Index)))
            || invals.iter().any(Option::is_some);
        if needs_records && n > 0 {
            let mut reader = Reader::new(&st.streams.data, &self.src);
            let mut inval_reader = st.streams.inval.as_ref().map(|s| Reader::new(s, &self.src));
            let positions = st
                .index
                .as_ref()
                .map(|idx| idx.records.get(&grp.record_id).map(Vec::as_slice).unwrap_or(&[]));
            let column = st.streams.column;
            let stride = self.stride(grp);
            let skip = grp.layout.rec_id_size as u64;
            let mut tmp = Vec::new();
            for k in range.clone() {
                let rec: &[u8] = if column {
                    let db = grp.layout.data_bytes as usize;
                    let ib = grp.layout.inval_bytes as usize;
                    tmp.clear();
                    tmp.extend_from_slice(reader.get(k * db as u64, db)?);
                    match inval_reader.as_mut() {
                        Some(ir) if ib > 0 => tmp.extend_from_slice(ir.get(k * ib as u64, ib)?),
                        _ => tmp.resize(db + ib, 0),
                    }
                    &tmp
                } else {
                    let pos = match positions {
                        Some(p) => p[k as usize],
                        None => k * stride + skip,
                    };
                    reader.get(pos, rec_len)?
                };
                for (i, plan) in plans.iter().enumerate() {
                    if let (Ok(plan), Some(sink)) = (plan, sinks[i].as_mut()) {
                        plan.push(rec, k, sink);
                    }
                    if let (Some((byte, mask)), Some(v)) = (invals[i], invalid[i].as_mut()) {
                        v.push(rec[byte] & mask != 0);
                    }
                }
            }
        } else {
            for (i, plan) in plans.iter().enumerate() {
                if let (Ok(plan @ Plan::Index), Some(sink)) = (plan, sinks[i].as_mut()) {
                    for k in range.clone() {
                        plan.push(&[], k, sink);
                    }
                }
            }
        }

        let mut out = Vec::with_capacity(channels.len());
        for (i, plan) in plans.into_iter().enumerate() {
            let plan = match plan {
                Ok(p) => p,
                Err(e) => {
                    out.push(Err(e));
                    continue;
                }
            };
            let ch = &grp.channels[channels[i]];
            let values = sinks[i].take().expect("a sink for each plan");
            let mut inv = invalid[i].take();
            if ch.all_invalid() {
                inv = Some(vec![true; n]);
            }
            let r = self.finish(grp, ch, &plan, values, &range, &st, &mut inv);
            out.push(
                r.map(|values| Samples { values, invalid: inv.filter(|v| v.iter().any(|&b| b)) }),
            );
        }
        Ok(out)
    }

    /// Resolve VLSD offsets and MLSD lengths into values.
    #[allow(clippy::too_many_arguments)]
    fn finish(
        &self,
        grp: &Group,
        ch: &Channel,
        plan: &Plan,
        values: decode::Values,
        range: &Range<u64>,
        st: &DgState,
        invalid: &mut Option<Vec<bool>>,
    ) -> Result<decode::Values> {
        let mark = |invalid: &mut Option<Vec<bool>>, i: usize, n: usize| {
            invalid.get_or_insert_with(|| vec![false; n])[i] = true;
        };
        match (&ch.storage, plan) {
            (Storage::SignalData(addr), Plan::Offset { .. }) => {
                let decode::Values::U64(offsets) = values else {
                    unreachable!("offset plans fill U64")
                };
                let mut w = Vec::new();
                let streams = data::v4_streams(&self.src.file, *addr, false, &mut w)?;
                let mut r = Reader::new(&streams.data, &self.src);
                let n = offsets.len();
                let mut items = Vec::with_capacity(n);
                let mut left = most_of(streams.data.len);
                for (i, &off) in offsets.iter().enumerate() {
                    match data::read_sd_value(&mut r, off) {
                        Ok(b) => items.push(count_in(&mut left, ch, &b)?),
                        Err(_) => {
                            items.push(Vec::new());
                            mark(invalid, i, n);
                        }
                    }
                }
                Ok(decode::var_values(ch.data_type, items))
            }
            (Storage::VlsdGroup(vg), Plan::Offset { .. }) => {
                let decode::Values::U64(offsets) = values else {
                    unreachable!("offset plans fill U64")
                };
                let vgrp = self.group(*vg)?;
                let recs = st.index.as_ref().and_then(|idx| idx.vlsd.get(&vgrp.record_id));
                let mut r = Reader::new(&st.streams.data, &self.src);
                let n = offsets.len();
                let mut items = Vec::with_capacity(n);
                let mut left = most_of(st.streams.data.len);
                for (i, &off) in offsets.iter().enumerate() {
                    match recs.and_then(|v| v.find(off)) {
                        Some((pos, len)) => {
                            items.push(count_in(&mut left, ch, r.get(pos, len as usize)?)?);
                        }
                        None => {
                            items.push(Vec::new());
                            mark(invalid, i, n);
                        }
                    }
                }
                Ok(decode::var_values(ch.data_type, items))
            }
            (Storage::Empty, _) => {
                let n = values.len();
                Ok(decode::var_values(ch.data_type, vec![Vec::new(); n]))
            }
            (Storage::MaxLength(len_ch), Plan::Bytes { .. } | Plan::Text { .. }) => {
                // The length channel, read as a plain value of the record (never recursively).
                let mut len_spec = grp
                    .channels
                    .get(*len_ch)
                    .ok_or_else(|| Error::Format("MLSD length channel missing".into()))?
                    .clone();
                len_spec.storage = Storage::Record;
                let len_plan = Plan::for_channel(&len_spec, grp.record_size(), None)?;
                let lens =
                    Samples { values: self.reread(grp, &len_plan, range, st)?, invalid: None };
                let raw = match values {
                    decode::Values::Bytes { width, data } => {
                        data.chunks(width.max(1)).map(<[u8]>::to_vec).collect::<Vec<_>>()
                    }
                    decode::Values::Text(_) => {
                        // Re-read as bytes so the length can cut them before decoding.
                        let mut bytes_ch = ch.clone();
                        bytes_ch.data_type = DataType::Bytes;
                        bytes_ch.storage = Storage::Record;
                        let plan = Plan::for_channel(&bytes_ch, grp.record_size(), None)?;
                        match self.reread(grp, &plan, range, st)? {
                            decode::Values::Bytes { width, data } => {
                                data.chunks(width.max(1)).map(<[u8]>::to_vec).collect()
                            }
                            // Shorter than a byte: there is nothing in it.
                            other => vec![Vec::new(); other.len()],
                        }
                    }
                    other => return Ok(other),
                };
                let items = raw
                    .into_iter()
                    .enumerate()
                    .map(|(i, mut b)| {
                        let len = lens.values.get_f64(i).unwrap_or(0.0).max(0.0) as usize;
                        b.truncate(len);
                        b
                    })
                    .collect();
                Ok(decode::var_values(ch.data_type, items))
            }
            _ => Ok(values),
        }
    }

    fn reread(
        &self,
        grp: &Group,
        plan: &Plan,
        range: &Range<u64>,
        st: &DgState,
    ) -> Result<decode::Values> {
        let mut sink = plan.sink(range.end.saturating_sub(range.start) as usize);
        let mut reader = Reader::new(&st.streams.data, &self.src);
        let positions = st
            .index
            .as_ref()
            .map(|idx| idx.records.get(&grp.record_id).map(Vec::as_slice).unwrap_or(&[]));
        // By columns the invalidation bytes are somewhere else, and nothing that is read here is
        // in them.
        let (stride, skip, len) = match st.streams.column {
            true => (grp.layout.data_bytes as u64, 0, grp.layout.data_bytes as usize),
            false => (self.stride(grp), grp.layout.rec_id_size as u64, grp.record_size()),
        };
        let mut record = vec![0; grp.record_size()];
        for k in range.clone() {
            let pos = match positions {
                Some(p) => p[k as usize],
                None => k * stride + skip,
            };
            record[..len].copy_from_slice(reader.get(pos, len)?);
            plan.push(&record, k, &mut sink);
        }
        Ok(sink)
    }

    /// The master channel of group `g` (its own, or a remote one in MDF 4.2).
    pub fn master_of(&self, g: usize) -> Option<(usize, usize)> {
        let grp = self.groups.get(g)?;
        if let Some(m) = grp.master {
            return Some((g, m));
        }
        let r = grp.remote_master?;
        self.groups.get(r)?.master.map(|m| (r, m))
    }

    /// Physical values of a channel: raw samples through its conversion.
    pub fn physical(ch: &Channel, samples: &Samples) -> Vec<Phys> {
        let v = &samples.values;
        let n = v.len();
        let integer = v.is_integer();
        (0..n)
            .map(|i| {
                if let Some(x) = v.get_f64(i) {
                    match &ch.conversion {
                        Some(c) => c.convert(x, integer),
                        None => Phys::Num(x),
                    }
                } else if let Some(s) = v.text_at(i) {
                    match &ch.conversion {
                        Some(c) => c.convert_text(s),
                        None => Phys::Text(s.to_string()),
                    }
                } else if let Some(b) = v.bytes_at(i) {
                    Phys::Text(b.iter().map(|x| format!("{x:02x}")).collect())
                } else {
                    Phys::Num(f64::NAN)
                }
            })
            .collect()
    }
}

/// How many bytes the values of a channel can have together that are in `len` bytes. Several may be
/// the same bytes, but in a damaged file that can be all of them, and those very long.
fn most_of(len: u64) -> u64 {
    len.max(1 << 29)
}

fn count_in(left: &mut u64, ch: &Channel, value: &[u8]) -> Result<Vec<u8>> {
    *left = left.checked_sub(value.len() as u64).ok_or_else(|| {
        Error::Format(format!("the values of channel {:?} are longer than the file", ch.name))
    })?;
    Ok(value.to_vec())
}

/// Bytes covered by a composed channel (structure or array), read as one byte value.
fn span(ch: &Channel) -> Option<usize> {
    if ch.children.is_empty() {
        return None;
    }
    let elem = (ch.bit_offset as u64 + ch.bit_count as u64).div_ceil(8);
    if let Some(a) = &ch.array {
        // Split arrays have at most 65536 elements, so this cannot overflow.
        let count = a.dims.iter().fold(1u64, |acc, &d| acc.saturating_mul(d));
        let len = a.byte_offset_base as i64 * (count as i64 - 1).max(0) + elem as i64;
        return Some(len.max(elem as i64).max(0) as usize);
    }
    Some(elem as usize)
}
