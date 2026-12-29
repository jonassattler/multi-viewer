//! MDF 3/4 into the internal model.
//!
//! - Every channel group becomes a group, and its master channel becomes the group's time base.
//!   A master measuring angle or distance, or no master at all, is flagged for the user to
//!   check.
//! - Every channel becomes a series. The members of structures and the elements of arrays are
//!   children of the composed channel.
//! - Values keep their raw type unless a conversion changes their meaning. Numeric conversions
//!   give physical f64 values. Enumerations (value/range → text) keep the raw numbers and get a
//!   value table. Text-to-text conversions give strings.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use mdf::{ConversionKind, Mdf, Phys, SyncKind, Target, ValueType};
use tsmodel::error::check_range;
use tsmodel::{
    Bitmap, Confidence, Context, DType, Data, Dataset, GroupKind, MetaValue, Metadata, Origin,
    Quantity, Result, SeriesId, SeriesInfo, Source, TimeBase, TimeBaseId, TimeKind, Unit,
    ValueTable, Values, VarArray,
};

fn err(e: mdf::Error) -> tsmodel::Error {
    match e {
        mdf::Error::Io(io) => tsmodel::Error::Io(io),
        mdf::Error::Format(m) => tsmodel::Error::Format(m),
        mdf::Error::Unsupported(m) => tsmodel::Error::Unsupported(m),
    }
}

/// What a series holds of its channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Repr {
    /// The raw values (no conversion, an enumeration, a bitfield, or a conversion that does not
    /// apply to the raw type).
    Raw,
    /// Physical numbers; text results of mixed conversions become invalid samples.
    Numbers,
    /// Physical texts (text-to-text conversions).
    Texts,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    group: usize,
    channel: usize,
    repr: Repr,
    len: u64,
}

/// How many records a group may lack for its series still to be shown, their samples invalid. A
/// file cut short lacks some; a count that is nonsense would ask for more memory than there is.
const MOST_MISSING: u64 = 1 << 28;

pub struct MdfSource {
    mdf: Mdf,
    entries: Vec<Entry>,
}

pub fn open(path: &Path) -> Result<(Dataset, Arc<dyn Source>)> {
    let mdf = Mdf::open(path).map_err(err)?;
    Ok(from_mdf(mdf, Origin::from_path(path, "MDF")))
}

/// The dataset and source of an opened file (also for files built in memory).
pub fn from_mdf(mdf: Mdf, origin: Origin) -> (Dataset, Arc<dyn Source>) {
    let (dataset, entries) = describe(&mdf, origin);
    (dataset, Arc::new(MdfSource { mdf, entries }))
}

/// A value/range → text conversion whose every outcome is a text or the raw value: the raw
/// numbers plus a value table say everything.
fn is_enumeration(kind: &ConversionKind) -> bool {
    let plain = |t: &Target| matches!(t, Target::Text(_) | Target::Identity);
    match kind {
        ConversionKind::ValueToText { entries, default } => {
            entries.iter().all(|(_, t)| plain(t)) && plain(default)
        }
        ConversionKind::RangeToText { entries, default } => {
            entries.iter().all(|(_, _, t)| plain(t)) && plain(default)
        }
        _ => false,
    }
}

fn repr(ch: &mdf::Channel, vt: ValueType) -> Repr {
    let Some(conv) = ch.conversion.as_deref() else { return Repr::Raw };
    if conv.is_identity() {
        return Repr::Raw;
    }
    match (vt, &conv.kind) {
        (ValueType::Text, ConversionKind::TextToValue { .. }) => Repr::Numbers,
        (ValueType::Text, ConversionKind::TextToText { .. }) => Repr::Texts,
        (ValueType::Text | ValueType::Bytes | ValueType::C32 | ValueType::C64, _) => Repr::Raw,
        (_, kind) if conv.takes_text() || is_enumeration(kind) => Repr::Raw,
        (_, ConversionKind::Bitfield(_)) => Repr::Raw,
        _ => Repr::Numbers,
    }
}

fn dtype(vt: ValueType, repr: Repr) -> DType {
    match repr {
        Repr::Numbers => DType::F64,
        Repr::Texts => DType::Str,
        Repr::Raw => match vt {
            ValueType::U8 => DType::U8,
            ValueType::U16 => DType::U16,
            ValueType::U32 => DType::U32,
            ValueType::U64 => DType::U64,
            ValueType::I8 => DType::I8,
            ValueType::I16 => DType::I16,
            ValueType::I32 => DType::I32,
            ValueType::I64 => DType::I64,
            ValueType::F32 => DType::F32,
            ValueType::F64 => DType::F64,
            ValueType::C32 => DType::C32,
            ValueType::C64 => DType::C64,
            ValueType::Bytes => DType::Bytes,
            ValueType::Text => DType::Str,
        },
    }
}

fn text(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

fn put_text(m: &mut Metadata, key: &str, value: &str) {
    if let Some(v) = text(value) {
        m.insert(key.to_owned(), MetaValue::Text(v));
    }
}

fn put_properties(m: &mut Metadata, props: &[(String, String)]) {
    for (k, v) in props {
        // A repeated key keeps every value.
        match m.get_mut(k) {
            Some(MetaValue::Text(old)) => {
                old.push_str("; ");
                old.push_str(v);
            }
            _ => {
                m.insert(k.clone(), MetaValue::Text(v.clone()));
            }
        }
    }
}

fn source_meta(m: &mut Metadata, s: &mdf::SourceInfo) {
    put_text(m, "source", &s.name);
    put_text(m, "source path", &s.path);
    put_text(m, "source comment", &s.comment);
    m.insert("source type".into(), MetaValue::Text(format!("{:?}", s.kind)));
    if s.bus != mdf::BusType::None {
        m.insert("bus".into(), MetaValue::Text(s.bus.name().into()));
    }
    if s.simulated {
        m.insert("simulated".into(), MetaValue::Bool(true));
    }
    for (k, v) in &s.properties {
        m.insert(format!("source.{k}"), MetaValue::Text(v.clone()));
    }
}

fn sync_name(s: SyncKind) -> &'static str {
    match s {
        SyncKind::None => "none",
        SyncKind::Time => "time",
        SyncKind::Angle => "angle",
        SyncKind::Distance => "distance",
        SyncKind::Index => "index",
        SyncKind::Other(_) => "other",
    }
}

/// A name for each group, unique within the file.
fn group_names(mdf: &Mdf, groups: &[usize]) -> BTreeMap<usize, String> {
    let mut names = BTreeMap::new();
    for &g in groups {
        let grp = &mdf.groups()[g];
        let first_line = grp.comment.lines().next().unwrap_or("").trim();
        let name = if let Some(n) = text(&grp.name) {
            n
        } else if let Some(n) = grp.source.as_ref().and_then(|s| text(&s.name)) {
            n
        } else if !first_line.is_empty() && first_line.chars().count() <= 40 {
            first_line.to_owned()
        } else {
            format!("Group {g}")
        };
        names.insert(g, name);
    }
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for n in names.values() {
        *count.entry(n.clone()).or_default() += 1;
    }
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for n in names.values_mut() {
        if count[n.as_str()] > 1 {
            let k = seen.entry(n.clone()).or_default();
            *k += 1;
            *n = format!("{n} #{k}");
        }
    }
    names
}

/// The x of group `g`: its master channel, if it has one of the right length.
fn time_base(mdf: &Mdf, g: usize, base: &[Option<usize>], name: &str) -> TimeBase {
    let n = mdf.groups()[g].cycles;
    if let Some((mg, mc)) = mdf.master_of(g) {
        let mgrp = &mdf.groups()[mg];
        let ch = &mgrp.channels[mc];
        let numeric = ch.value_type().is_some_and(ValueType::is_numeric);
        if let (Some(b), true, true) = (base[mg], mgrp.cycles == n, numeric) {
            let (quantity, confidence, note) = match ch.sync {
                SyncKind::Time => (Quantity::Time, Confidence::Certain, "the group's time master"),
                SyncKind::Angle => (
                    Quantity::Angle,
                    Confidence::Guessed,
                    "the master channel measures angle, not time",
                ),
                SyncKind::Distance => (
                    Quantity::Distance,
                    Confidence::Guessed,
                    "the master channel measures distance, not time",
                ),
                SyncKind::Index => (
                    Quantity::Index,
                    Confidence::Guessed,
                    "the master channel is an index, not a time",
                ),
                SyncKind::None | SyncKind::Other(_) => (
                    Quantity::Other,
                    Confidence::Guessed,
                    "the master channel does not say what it measures",
                ),
            };
            let remote = if mg == g { "" } else { " (shared with another group)" };
            return TimeBase {
                id: TimeBaseId(0),
                name: format!("{name}: {}", ch.name),
                len: n,
                kind: TimeKind::Series(SeriesId((b + mc) as u32)),
                quantity,
                unit: Unit::from_raw(&ch.unit),
                confidence,
                sparse: false,
                note: Some(format!("{note}{remote}")),
                source: 0,
                original: None,
            };
        }
    }
    TimeBase::index(
        TimeBaseId(0),
        &format!("{name}: record index"),
        n,
        "the group has no usable master channel; the record index stands in",
    )
}

fn file_metadata(mdf: &Mdf, ds: &mut Dataset) {
    let h = mdf.header();
    let m = &mut ds.metadata;
    put_text(m, "comment", &h.comment);
    put_properties(m, &h.properties);
    put_text(m, "program", mdf.program());
    if let Some(o) = h.tz_offset_min {
        m.insert("time zone offset [min]".into(), MetaValue::Int(o.into()));
    }
    if let Some(o) = h.dst_offset_min {
        m.insert("DST offset [min]".into(), MetaValue::Int(o.into()));
    }
    if h.local_time {
        m.insert(
            "start time".into(),
            MetaValue::Text("local time of the recording; the file gives no UTC offset".into()),
        );
    }
    if let Some(a) = h.start_angle_rad {
        m.insert("start angle [rad]".into(), MetaValue::Float(a));
    }
    if let Some(d) = h.start_distance_m {
        m.insert("start distance [m]".into(), MetaValue::Float(d));
    }
    if let Some(u) = mdf.unfinalized() {
        m.insert(
            "unfinalised".into(),
            MetaValue::Text(format!("flags {:#06x}, custom {:#06x}", u.standard, u.custom)),
        );
    }
    let history: Vec<MetaValue> = mdf
        .history()
        .iter()
        .map(|e| {
            let mut x = Metadata::new();
            x.insert("time".into(), MetaValue::Text(tsmodel::meta::format_utc_ns(e.time_ns)));
            put_text(&mut x, "comment", &e.comment);
            put_properties(&mut x, &e.properties);
            MetaValue::Map(x)
        })
        .collect();
    if !history.is_empty() {
        m.insert("history".into(), MetaValue::List(history));
    }
    let events: Vec<MetaValue> = mdf
        .events()
        .iter()
        .map(|e| {
            let mut x = Metadata::new();
            put_text(&mut x, "name", &e.name);
            put_text(&mut x, "comment", &e.comment);
            x.insert("at".into(), MetaValue::Float(e.value));
            x.insert("axis".into(), MetaValue::Text(sync_name(e.sync).into()));
            x.insert("type".into(), MetaValue::UInt(e.kind.into()));
            if let Some(p) = e.parent {
                x.insert("parent".into(), MetaValue::UInt(p as u64));
            }
            MetaValue::Map(x)
        })
        .collect();
    if !events.is_empty() {
        m.insert("events".into(), MetaValue::List(events));
    }
    let attachments: Vec<MetaValue> = mdf
        .attachments()
        .iter()
        .map(|a| {
            let mut x = Metadata::new();
            put_text(&mut x, "file name", &a.file_name);
            put_text(&mut x, "MIME type", &a.mime_type);
            put_text(&mut x, "comment", &a.comment);
            x.insert("embedded".into(), MetaValue::Bool(a.embedded));
            x.insert("compressed".into(), MetaValue::Bool(a.compressed));
            if a.original_size > 0 {
                x.insert("size".into(), MetaValue::UInt(a.original_size));
            }
            MetaValue::Map(x)
        })
        .collect();
    if !attachments.is_empty() {
        m.insert("attachments".into(), MetaValue::List(attachments));
    }
}

fn channel_metadata(ch: &mdf::Channel) -> Metadata {
    let mut m = Metadata::new();
    m.insert("data type".into(), MetaValue::Text(ch.data_type.name()));
    m.insert(
        "position".into(),
        MetaValue::Text(format!(
            "byte {}, bit {}, {} bits",
            ch.byte_offset, ch.bit_offset, ch.bit_count
        )),
    );
    let kind = match ch.kind {
        mdf::ChannelKind::Value => None,
        mdf::ChannelKind::Vlsd => Some("variable length (VLSD)".to_owned()),
        mdf::ChannelKind::Master => Some(format!("master ({})", sync_name(ch.sync))),
        mdf::ChannelKind::VirtualMaster => {
            Some(format!("virtual master ({}, from the record index)", sync_name(ch.sync)))
        }
        mdf::ChannelKind::Sync => Some(format!("synchronisation ({})", sync_name(ch.sync))),
        mdf::ChannelKind::Mlsd => Some("maximum length (MLSD)".to_owned()),
        mdf::ChannelKind::VirtualData => Some("virtual (from the record index)".to_owned()),
        mdf::ChannelKind::Other(k) => Some(format!("channel type {k}")),
    };
    if let Some(k) = kind {
        m.insert("channel type".into(), MetaValue::Text(k));
    }
    if let Some(d) = &ch.display_name {
        put_text(&mut m, "display name", d);
    }
    if let Some(b) = ch.invalidation_bit {
        m.insert("invalidation bit".into(), MetaValue::UInt(b.into()));
    }
    if ch.all_invalid() {
        m.insert("all samples invalid".into(), MetaValue::Bool(true));
    }
    if let Some(p) = ch.precision {
        m.insert("precision".into(), MetaValue::UInt(p.into()));
    }
    let range = |(lo, hi): (f64, f64)| MetaValue::Text(format!("{lo} … {hi}"));
    if let Some(r) = ch.value_range {
        m.insert("value range".into(), range(r));
    }
    if let Some(r) = ch.limits {
        m.insert("limits".into(), range(r));
    }
    if let Some(r) = ch.limits_ext {
        m.insert("extended limits".into(), range(r));
    }
    if let Some(c) = &ch.conversion {
        put_text(&mut m, "conversion name", &c.name);
        put_text(&mut m, "conversion comment", &c.comment);
    }
    if let Some(a) = &ch.array {
        let dims: Vec<String> = a.dims.iter().map(u64::to_string).collect();
        m.insert("array dimensions".into(), MetaValue::Text(dims.join(" × ")));
        if !a.index.is_empty() {
            let idx: String = a.index.iter().map(|i| format!("[{i}]")).collect();
            m.insert("array index".into(), MetaValue::Text(idx));
        }
    }
    if let Some(s) = &ch.source {
        source_meta(&mut m, s);
    }
    put_properties(&mut m, &ch.properties);
    m
}

fn describe(mdf: &Mdf, mut origin: Origin) -> (Dataset, Vec<Entry>) {
    origin.format_version = Some(mdf.version().to_string());
    let mut ds = Dataset::new(origin);
    ds.start_time_ns = mdf.header().start_time_ns;
    file_metadata(mdf, &mut ds);
    ds.warnings = mdf.warnings();

    // VLSD groups hold another group's values, not samples of their own.
    let groups: Vec<usize> =
        (0..mdf.groups().len()).filter(|&g| !mdf.groups()[g].is_vlsd()).collect();
    // Series are added group after group, channel after channel: channel c of group g is
    // series base[g] + c.
    let mut base = vec![None; mdf.groups().len()];
    let mut next = 0;
    for &g in &groups {
        base[g] = Some(next);
        next += mdf.groups()[g].channels.len();
    }
    let names = group_names(mdf, &groups);
    let mut entries = Vec::with_capacity(next);
    for &g in &groups {
        let grp = &mdf.groups()[g];
        let kind = if grp.is_bus_event() { GroupKind::Bus } else { GroupKind::Channels };
        let gid = ds.add_group(&names[&g], kind, None);
        {
            let group = &mut ds.groups[gid.0 as usize];
            group.comment = text(&grp.comment);
            let m = &mut group.metadata;
            m.insert("data group".into(), MetaValue::UInt(grp.data_group as u64));
            m.insert("record ID".into(), MetaValue::UInt(grp.record_id));
            m.insert("records".into(), MetaValue::UInt(grp.cycles));
            put_text(m, "acquisition name", &grp.name);
            if let Some(c) = mdf.data_group_comment(grp.data_group) {
                put_text(m, "data group comment", c);
            }
            if let Some(s) = &grp.source {
                source_meta(m, s);
            }
            put_properties(m, &grp.properties);
        }
        let tb = ds.add_time_base(time_base(mdf, g, &base, &names[&g]));
        let first = base[g].expect("listed group");
        for (c, ch) in grp.channels.iter().enumerate() {
            let vt = ch.value_type();
            let repr = vt.map_or(Repr::Raw, |vt| repr(ch, vt));
            let dt = vt.map_or(DType::Bytes, |vt| dtype(vt, repr));
            let mut s = SeriesInfo::new(SeriesId(0), &ch.name, dt, grp.cycles, tb);
            s.group = Some(gid);
            s.unit = Unit::from_raw(&ch.unit);
            s.comment = text(&ch.comment);
            if let Some(conv) = ch.conversion.as_deref().filter(|c| !c.is_identity()) {
                let mut d = conv.describe();
                if repr == Repr::Raw && !is_enumeration(&conv.kind) {
                    d.push_str(" (values shown raw)");
                } else if repr == Repr::Numbers && conv.has_text_output() {
                    d.push_str(" (text results shown as invalid samples)");
                }
                s.conversion = Some(d);
                if repr == Repr::Raw && is_enumeration(&conv.kind) {
                    s.value_table = conv
                        .value_table()
                        .map(|t| ValueTable { entries: t.entries, default: t.default });
                }
            }
            // Composed channels come before their parts.
            s.parent = ch.parent.filter(|&p| p < c).map(|p| SeriesId((first + p) as u32));
            s.is_master = grp.master == Some(c);
            s.has_invalidation = ch.invalidation_bit.is_some()
                || ch.all_invalid()
                || matches!(ch.kind, mdf::ChannelKind::Vlsd)
                || (repr == Repr::Numbers
                    && ch.conversion.as_deref().is_some_and(|c| c.has_text_output()));
            if vt.is_none() {
                s.metadata.insert(
                    "unreadable".into(),
                    MetaValue::Text(format!("{} is not supported", ch.data_type.name())),
                );
            }
            s.metadata.extend(channel_metadata(ch));
            ds.add_series(s);
            entries.push(Entry { group: g, channel: c, repr, len: grp.cycles });
        }
    }
    (ds, entries)
}

/// Samples of one channel as the series' values, `n` long: missing records (a file cut short)
/// are padded and marked invalid; extra ones are dropped.
fn values(ch: &mdf::Channel, repr: Repr, samples: mdf::Samples, n: usize) -> Values {
    let len = samples.len();
    let mut valid: Option<Vec<bool>> =
        samples.invalid.as_ref().map(|inv| inv.iter().map(|&x| !x).collect());
    let mut mark = |i: usize| valid.get_or_insert_with(|| vec![true; len])[i] = false;
    let data = match repr {
        Repr::Raw => raw_data(samples.values),
        Repr::Numbers => {
            let conv = ch.conversion.as_deref().expect("a conversion");
            if conv.has_text_output() || conv.takes_text() {
                let phys = Mdf::physical(ch, &samples);
                let mut out = Vec::with_capacity(len);
                for (i, p) in phys.into_iter().enumerate() {
                    match p {
                        Phys::Num(x) => out.push(x),
                        Phys::Text(_) => {
                            out.push(f64::NAN);
                            mark(i);
                        }
                    }
                }
                Data::F64(out)
            } else {
                let raw = samples.values.to_f64().unwrap_or_default();
                Data::F64(conv.numbers(&raw, samples.values.is_integer()))
            }
        }
        Repr::Texts => {
            let phys = Mdf::physical(ch, &samples);
            Data::strings(phys.into_iter().map(|p| match p {
                Phys::Text(t) => t,
                Phys::Num(x) => x.to_string(),
            }))
        }
    };
    if data.len() != n {
        let v = valid.get_or_insert_with(|| vec![true; data.len()]);
        v.resize(n, false);
    }
    let data = fit(data, n);
    Values {
        data,
        validity: valid.filter(|v| v.iter().any(|x| !x)).map(|v| Bitmap::from_bools(&v)),
    }
}

fn raw_data(v: mdf::Values) -> Data {
    match v {
        mdf::Values::U8(x) => Data::U8(x),
        mdf::Values::U16(x) => Data::U16(x),
        mdf::Values::U32(x) => Data::U32(x),
        mdf::Values::U64(x) => Data::U64(x),
        mdf::Values::I8(x) => Data::I8(x),
        mdf::Values::I16(x) => Data::I16(x),
        mdf::Values::I32(x) => Data::I32(x),
        mdf::Values::I64(x) => Data::I64(x),
        mdf::Values::F32(x) => Data::F32(x),
        mdf::Values::F64(x) => Data::F64(x),
        mdf::Values::C32(x) => Data::C32(x),
        mdf::Values::C64(x) => Data::C64(x),
        mdf::Values::Bytes { width, data } => {
            let n = data.len().checked_div(width).unwrap_or(0);
            let mut a = VarArray::with_capacity(n, data.len());
            for chunk in data.chunks_exact(width.max(1)) {
                a.push(chunk);
            }
            Data::Bytes(a)
        }
        mdf::Values::VarBytes { offsets, data } => {
            let mut a = VarArray::with_capacity(offsets.len().saturating_sub(1), data.len());
            for w in offsets.windows(2) {
                a.push(&data[w[0]..w[1]]);
            }
            Data::Bytes(a)
        }
        mdf::Values::Text(t) => Data::strings(t),
    }
}

/// Cut or pad (with zeros, NaN or empty values) to `n` samples.
fn fit(data: Data, n: usize) -> Data {
    fn resize<T: Clone>(mut v: Vec<T>, n: usize, fill: T) -> Vec<T> {
        v.resize(n, fill);
        v
    }
    fn var(a: VarArray, n: usize) -> VarArray {
        let mut out = a.slice(0, a.len().min(n));
        while out.len() < n {
            out.push(&[]);
        }
        out
    }
    if data.len() == n {
        return data;
    }
    match data {
        Data::Bool(v) => Data::Bool(resize(v, n, false)),
        Data::I8(v) => Data::I8(resize(v, n, 0)),
        Data::I16(v) => Data::I16(resize(v, n, 0)),
        Data::I32(v) => Data::I32(resize(v, n, 0)),
        Data::I64(v) => Data::I64(resize(v, n, 0)),
        Data::U8(v) => Data::U8(resize(v, n, 0)),
        Data::U16(v) => Data::U16(resize(v, n, 0)),
        Data::U32(v) => Data::U32(resize(v, n, 0)),
        Data::U64(v) => Data::U64(resize(v, n, 0)),
        Data::F32(v) => Data::F32(resize(v, n, f32::NAN)),
        Data::F64(v) => Data::F64(resize(v, n, f64::NAN)),
        Data::C32(v) => Data::C32(resize(v, n, [f32::NAN; 2])),
        Data::C64(v) => Data::C64(resize(v, n, [f64::NAN; 2])),
        Data::Str(a) => Data::Str(var(a, n)),
        Data::Bytes(a) => Data::Bytes(var(a, n)),
        Data::Record(_) => unreachable!("MDF has no records of values"),
    }
}

impl MdfSource {
    fn entry(&self, id: SeriesId) -> Result<Entry> {
        self.entries.get(id.0 as usize).copied().ok_or(tsmodel::Error::UnknownSeries(id.0))
    }

    fn channel(&self, e: &Entry) -> &mdf::Channel {
        &self.mdf.groups()[e.group].channels[e.channel]
    }

    /// How many of the records `e`'s group claims are in the file.
    fn held(&self, e: &Entry) -> Result<u64> {
        let have = self.mdf.available(e.group).map_err(err)?.min(e.len);
        if e.len - have > MOST_MISSING {
            return Err(tsmodel::Error::Format(format!(
                "the group claims {} records, the file holds {have}",
                e.len
            )));
        }
        Ok(have)
    }
}

impl Source for MdfSource {
    fn check(&self) -> Result<()> {
        self.mdf.check().map_err(err)
    }

    fn read_series(
        &self,
        _ctx: &dyn Context,
        id: SeriesId,
        range: Option<Range<u64>>,
    ) -> Result<Values> {
        let e = self.entry(id)?;
        let range = range.unwrap_or(0..e.len);
        check_range(&range, e.len)?;
        let n = (range.end - range.start) as usize;
        // Records the file claims but does not hold are padded, invalid.
        let have = self.held(&e)?;
        let read = range.start.min(have)..range.end.min(have);
        let samples = self.mdf.read(e.group, e.channel, Some(read)).map_err(err)?;
        Ok(values(self.channel(&e), e.repr, samples, n))
    }

    /// The channels of one channel group are read in one pass over its records.
    fn batch_of(&self, id: SeriesId) -> u64 {
        self.entry(id).map_or(u64::MAX - u64::from(id.0), |e| e.group as u64)
    }

    /// One pass over the records of each group for all the series asked for in it.
    fn read_many(&self, _ctx: &dyn Context, ids: &[SeriesId]) -> Vec<Result<Values>> {
        let mut out: Vec<Option<Result<Values>>> = ids.iter().map(|_| None).collect();
        let mut by_group: BTreeMap<usize, Vec<(usize, Entry)>> = BTreeMap::new();
        for (k, &id) in ids.iter().enumerate() {
            match self.entry(id) {
                Ok(e) => by_group.entry(e.group).or_default().push((k, e)),
                Err(x) => out[k] = Some(Err(x)),
            }
        }
        for (g, list) in by_group {
            // The group's channels all have its records, so what holds for one holds for all.
            if let Err(x) = self.held(&list[0].1) {
                let what = x.to_string();
                for (k, _) in list {
                    out[k] = Some(Err(tsmodel::Error::Format(what.clone())));
                }
                continue;
            }
            let channels: Vec<usize> = list.iter().map(|(_, e)| e.channel).collect();
            let results = self.mdf.read_many(g, &channels, None);
            for ((k, e), r) in list.into_iter().zip(results) {
                out[k] = Some(
                    r.map(|s| values(self.channel(&e), e.repr, s, e.len as usize)).map_err(err),
                );
            }
        }
        out.into_iter().map(|r| r.expect("every id answered")).collect()
    }
}
