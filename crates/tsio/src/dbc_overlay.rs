//! Decode the raw CAN frames of a dataset with a DBC file.
//!
//! Each message found in the frames becomes a group under its bus, and each signal a series of
//! physical values. All signals of a message share one time base, the times of that message's
//! frames, so those times are stored once however many signals the message has. Multiplexed
//! signals only exist in some frames, so each set of signals present in the same frames gets a
//! time base of its own.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use dbc::{ByteOrder, Database, Match, Message, Multiplex, Signal, ValueType};
use tsmodel::error::check_range;
use tsmodel::{
    Bitmap, Context, DType, Data, Dataset, DatasetHandle, Error, GroupId, GroupKind, MetaValue,
    Result, SeriesId, SeriesInfo, Source, TimeBase, TimeBaseId, TimeKind, Unit, ValueTable, Values,
};

/// The columns of a table of raw CAN frames (MDF bus logging: `CAN_DataFrame`).
#[derive(Clone, Debug, PartialEq)]
pub struct CanFrames {
    pub group: Option<GroupId>,
    pub time_base: TimeBaseId,
    pub id: SeriesId,
    /// Extended-identifier flag; without it, bit 31 of the identifier says.
    pub ide: Option<SeriesId>,
    pub data: SeriesId,
    pub bus: Option<SeriesId>,
}

/// Every table of CAN data frames in the dataset.
pub fn can_frames(ds: &Dataset) -> Vec<CanFrames> {
    let mut out = Vec::new();
    for parent in &ds.series {
        let leaf = parent.name.rsplit('.').next().unwrap_or("");
        if leaf != "CAN_DataFrame" || parent.children.is_empty() {
            continue;
        }
        let child =
            |name: &str| {
                parent.children.iter().copied().find(|c| {
                    ds.series(*c).is_some_and(|s| s.name.rsplit('.').next() == Some(name))
                })
            };
        let (Some(id), Some(data)) = (child("ID"), child("DataBytes")) else { continue };
        let Some(info) = ds.series(data) else { continue };
        out.push(CanFrames {
            group: info.group,
            time_base: info.time_base,
            id,
            ide: child("IDE"),
            data,
            bus: child("BusChannel"),
        });
    }
    out
}

/// What applying a DBC file found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DbcReport {
    /// The source index of the overlay holding the decoded signals.
    pub source: u16,
    pub messages: usize,
    pub signals: usize,
    pub frames_decoded: u64,
    /// Frames whose identifier the DBC does not define, by (identifier, extended), with counts;
    /// the most frequent first.
    pub unknown: Vec<(u32, bool, u64)>,
    /// Signals of decoded messages that no frame contained (multiplexed out).
    pub never_present: usize,
}

#[derive(Clone, Debug)]
struct SigRef {
    frames: usize,
    msg: usize,
    sig: usize,
    list: Arc<Vec<u32>>,
}

struct DbcSource {
    db: Arc<Database>,
    frames: Vec<CanFrames>,
    first: u32,
    series: Vec<SigRef>,
    times: HashMap<TimeBaseId, (usize, Arc<Vec<u32>>)>,
}

impl DbcSource {
    fn sig(&self, id: SeriesId) -> Result<&SigRef> {
        id.0.checked_sub(self.first)
            .and_then(|i| self.series.get(i as usize))
            .ok_or(Error::UnknownSeries(id.0))
    }
}

fn whole(range: Option<Range<u64>>, len: usize) -> Result<Range<usize>> {
    let r = range.unwrap_or(0..len as u64);
    check_range(&r, len as u64)?;
    Ok(r.start as usize..r.end as usize)
}

impl Source for DbcSource {
    fn read_series(
        &self,
        ctx: &dyn Context,
        id: SeriesId,
        range: Option<Range<u64>>,
    ) -> Result<Values> {
        let r = self.sig(id)?;
        let payload = ctx.series(self.frames[r.frames].data)?;
        let sig = &self.db.messages[r.msg].signals[r.sig];
        let range = whole(range, r.list.len())?;
        let mut out = Vec::with_capacity(range.len());
        let mut valid = Vec::with_capacity(range.len());
        for &k in &r.list[range] {
            let v = payload.data.bytes_at(k as usize).and_then(|d| sig.decode(d));
            out.push(v.unwrap_or(f64::NAN));
            valid.push(v.is_some());
        }
        let validity = valid.iter().any(|v| !v).then(|| Bitmap::from_bools(&valid));
        Ok(Values { data: Data::F64(out), validity })
    }

    /// The signals of one bus's frames are decoded together: their frames read once.
    fn batch_of(&self, id: SeriesId) -> u64 {
        self.sig(id).map_or(u64::MAX - u64::from(id.0), |r| r.frames as u64)
    }

    fn read_time(
        &self,
        ctx: &dyn Context,
        id: TimeBaseId,
        range: Option<Range<u64>>,
    ) -> Result<Vec<f64>> {
        let (frames, list) = self.times.get(&id).ok_or(Error::UnknownTimeBase(id.0))?;
        let t = ctx.time(self.frames[*frames].time_base)?;
        let range = whole(range, list.len())?;
        Ok(list[range].iter().map(|&k| t.get(k as u64).unwrap_or(f64::NAN)).collect())
    }
}

fn int_at(v: &Values, k: usize) -> Option<u64> {
    v.data.get_f64(k).filter(|x| x.is_finite() && *x >= 0.0).map(|x| x as u64)
}

fn signal_description(sig: &Signal) -> String {
    let order = match sig.byte_order {
        ByteOrder::LittleEndian => "Intel",
        ByteOrder::BigEndian => "Motorola",
    };
    let kind = match sig.value_type {
        ValueType::Integer if sig.signed => "signed",
        ValueType::Integer => "unsigned",
        ValueType::Float32 => "float32",
        ValueType::Float64 => "float64",
    };
    format!(
        "DBC: {kind} {order} bits {}+{}, × {} + {}",
        sig.start_bit, sig.size, sig.factor, sig.offset
    )
}

fn multiplexing(msg: &Message, sig: &Signal) -> Option<String> {
    if let Some((switch, ranges)) = &sig.mux_ranges {
        let r: Vec<String> = ranges
            .iter()
            .map(|(lo, hi)| if lo == hi { lo.to_string() } else { format!("{lo}–{hi}") })
            .collect();
        return Some(format!("when {switch} is {}", r.join(", ")));
    }
    let switch = || msg.multiplexor().map_or("?".to_owned(), |i| msg.signals[i].name.clone());
    match sig.multiplex {
        Multiplex::None => None,
        Multiplex::Multiplexor => Some("multiplexor".into()),
        Multiplex::Multiplexed(k) => Some(format!("when {} is {k}", switch())),
        Multiplex::MultiplexedMultiplexor(k) => {
            Some(format!("multiplexor, present when {} is {k}", switch()))
        }
    }
}

/// Decode the dataset's CAN frames with `db` and add the signals to it. `name` is shown as the
/// signals' origin (the DBC's file name). `mode` defaults to J1939 matching when the DBC says
/// it describes J1939.
pub fn apply_dbc(
    handle: &DatasetHandle,
    db: Arc<Database>,
    name: &str,
    mode: Option<Match>,
) -> Result<DbcReport> {
    let ds = handle.dataset();
    let frames = can_frames(&ds);
    if frames.is_empty() {
        return Err(Error::Unsupported(format!(
            "{} holds no raw CAN frames to decode",
            ds.origin.file_name()
        )));
    }
    let mode = mode.unwrap_or(if db.is_j1939() { Match::J1939 } else { Match::Exact });
    let mut report = DbcReport::default();
    let mut unknown: HashMap<(u32, bool), u64> = HashMap::new();
    // (frame table, bus, message, J1939 source address) → frames of that message. In J1939
    // the same parameter group sent by different ECUs is different data: kept apart.
    let mut found: BTreeMap<(usize, u64, usize, Option<u8>), Vec<u32>> = BTreeMap::new();
    let mut payloads = Vec::new();
    // Which message an identifier is of: a log has millions of frames and few identifiers.
    let mut messages: HashMap<(u32, bool), Option<usize>> = HashMap::new();
    for (fi, f) in frames.iter().enumerate() {
        let ids = handle.series(f.id)?;
        let ide = f.ide.map(|s| handle.series(s)).transpose()?;
        let bus = f.bus.map(|s| handle.series(s)).transpose()?;
        for k in 0..ids.len() {
            if !ids.is_valid(k) {
                continue;
            }
            let Some(raw) = int_at(&ids, k) else { continue };
            let extended = raw & 0x8000_0000 != 0
                || ide.as_ref().and_then(|v| int_at(v, k)).is_some_and(|x| x != 0);
            let id = (raw & 0x1FFF_FFFF) as u32;
            let message =
                messages.entry((id, extended)).or_insert_with(|| db.find_index(id, extended, mode));
            match *message {
                Some(m) => {
                    let b = bus.as_ref().and_then(|v| int_at(v, k)).unwrap_or(0);
                    let sa = (mode == Match::J1939 && extended).then_some((id & 0xFF) as u8);
                    found.entry((fi, b, m, sa)).or_default().push(k as u32);
                    report.frames_decoded += 1;
                }
                None => *unknown.entry((id, extended)).or_default() += 1,
            }
        }
        payloads.push(handle.series(f.data)?);
    }
    let mut unknown: Vec<(u32, bool, u64)> =
        unknown.into_iter().map(|((i, e), n)| (i, e, n)).collect();
    unknown.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    report.unknown = unknown;

    // Which frames each signal is in. Signals present in the same frames share a time base.
    struct Planned {
        key: (usize, u64, usize, Option<u8>),
        lists: Vec<Option<Arc<Vec<u32>>>>,
    }
    let mut planned = Vec::new();
    for (key, list) in found {
        let msg = &db.messages[key.2];
        let all = Arc::new(list);
        let payload = &payloads[key.0];
        let mut lists = Vec::with_capacity(msg.signals.len());
        let mut shared: HashMap<Vec<u32>, Arc<Vec<u32>>> = HashMap::new();
        for i in 0..msg.signals.len() {
            let present: Vec<u32> = all
                .iter()
                .copied()
                .filter(|&k| {
                    payload.data.bytes_at(k as usize).is_some_and(|d| msg.is_present(i, d))
                })
                .collect();
            if present.is_empty() {
                report.never_present += 1;
                lists.push(None);
            } else if present.len() == all.len() {
                lists.push(Some(all.clone()));
            } else {
                let l = shared.entry(present.clone()).or_insert_with(|| Arc::new(present)).clone();
                lists.push(Some(l));
            }
        }
        planned.push(Planned { key, lists });
    }

    let db2 = db.clone();
    let name = name.to_owned();
    let mut counts = (0usize, 0usize);
    let source = handle.add_overlay(|ds, index| {
        let first = ds.series.len() as u32;
        let mut series = Vec::new();
        let mut times = HashMap::new();
        let mut bus_groups: HashMap<(usize, u64), GroupId> = HashMap::new();
        let mut buses: HashMap<usize, std::collections::BTreeSet<u64>> = HashMap::new();
        let mut senders: HashMap<(usize, u64, usize), usize> = HashMap::new();
        for p in &planned {
            buses.entry(p.key.0).or_default().insert(p.key.1);
            *senders.entry((p.key.0, p.key.1, p.key.2)).or_default() += 1;
        }
        for p in &planned {
            let (fi, bus, mi, sa) = p.key;
            let f = &frames[fi];
            let msg = &db2.messages[mi];
            let frame_tb =
                ds.time_base(f.time_base).cloned().ok_or(Error::UnknownTimeBase(f.time_base.0))?;
            // A bus group when the table holds several buses, so messages do not mix.
            let parent = if buses.get(&fi).is_some_and(|b| b.len() > 1) {
                *bus_groups
                    .entry((fi, bus))
                    .or_insert_with(|| ds.add_group(&format!("CAN {bus}"), GroupKind::Bus, f.group))
            } else {
                f.group.unwrap_or_else(|| {
                    *bus_groups
                        .entry((fi, 0))
                        .or_insert_with(|| ds.add_group("CAN", GroupKind::Bus, None))
                })
            };
            let group_name = match sa {
                Some(sa) if senders[&(fi, bus, mi)] > 1 => format!("{} (SA {sa:#04X})", msg.name),
                _ => msg.name.clone(),
            };
            let gid = ds.add_group(&group_name, GroupKind::Message, Some(parent));
            {
                let g = &mut ds.groups[gid.0 as usize];
                g.comment = msg.comment.clone();
                let m = &mut g.metadata;
                let id = if msg.extended {
                    format!("{:#010X} (extended)", msg.id)
                } else {
                    format!("{:#05X}", msg.id)
                };
                m.insert("identifier".into(), MetaValue::Text(id));
                m.insert("length [bytes]".into(), MetaValue::UInt(msg.size.into()));
                if let Some(sa) = sa {
                    m.insert("source address".into(), MetaValue::Text(format!("{sa:#04X}")));
                    m.insert(
                        "PGN".into(),
                        MetaValue::Text(format!("{:#07X}", dbc::j1939_pgn(msg.id))),
                    );
                }
                if !msg.transmitter.is_empty() && msg.transmitter != "Vector__XXX" {
                    m.insert("transmitter".into(), MetaValue::Text(msg.transmitter.clone()));
                }
                if let Some(c) = db2.cycle_time_ms(msg) {
                    m.insert("cycle time [ms]".into(), MetaValue::Float(c));
                }
                if db2.is_fd(msg) {
                    m.insert("CAN FD".into(), MetaValue::Bool(true));
                }
                m.insert("DBC".into(), MetaValue::Text(name.clone()));
            }
            let mut tbs: HashMap<*const Vec<u32>, TimeBaseId> = HashMap::new();
            for (si, list) in p.lists.iter().enumerate() {
                let Some(list) = list else { continue };
                let sig = &msg.signals[si];
                let tb = *tbs.entry(Arc::as_ptr(list)).or_insert_with(|| {
                    let mux = (list.len()
                        != p.lists.iter().flatten().map(|l| l.len()).max().unwrap_or(0))
                    .then(|| multiplexing(msg, sig))
                    .flatten();
                    let tb = ds.add_time_base(TimeBase {
                        id: TimeBaseId(0),
                        name: match &mux {
                            Some(m) => format!("{group_name} frames {m}"),
                            None => format!("{group_name} frames"),
                        },
                        len: list.len() as u64,
                        kind: TimeKind::Source,
                        quantity: frame_tb.quantity,
                        unit: frame_tb.unit.clone(),
                        confidence: frame_tb.confidence,
                        sparse: false,
                        note: Some(format!(
                            "times of the {group_name} frames in {}",
                            frame_tb.name
                        )),
                        source: index,
                        original: None,
                    });
                    times.insert(tb, (fi, list.clone()));
                    tb
                });
                let mut s =
                    SeriesInfo::new(SeriesId(0), &sig.name, DType::F64, list.len() as u64, tb);
                s.group = Some(gid);
                s.unit = Unit::from_raw(&sig.unit);
                s.comment = sig.comment.clone();
                s.conversion = Some(signal_description(sig));
                if !sig.value_table.is_empty() {
                    s.value_table = Some(ValueTable {
                        entries: sig
                            .value_table
                            .iter()
                            .map(|(v, t)| {
                                let x = *v as f64 * sig.factor + sig.offset;
                                (x, x, t.clone())
                            })
                            .collect(),
                        default: None,
                    });
                }
                let m = &mut s.metadata;
                m.insert("message".into(), MetaValue::Text(msg.name.clone()));
                m.insert("start bit".into(), MetaValue::UInt(sig.start_bit.into()));
                m.insert("size [bits]".into(), MetaValue::UInt(sig.size.into()));
                m.insert("factor".into(), MetaValue::Float(sig.factor));
                m.insert("offset".into(), MetaValue::Float(sig.offset));
                if sig.min != 0.0 || sig.max != 0.0 {
                    m.insert("range".into(), MetaValue::Text(format!("{} … {}", sig.min, sig.max)));
                }
                if let Some(mx) = multiplexing(msg, sig) {
                    m.insert("multiplexing".into(), MetaValue::Text(mx));
                }
                let receivers: Vec<&str> = sig
                    .receivers
                    .iter()
                    .map(String::as_str)
                    .filter(|r| *r != "Vector__XXX")
                    .collect();
                if !receivers.is_empty() {
                    m.insert("receivers".into(), MetaValue::Text(receivers.join(", ")));
                }
                for (k, v) in &sig.attributes {
                    m.insert(format!("DBC.{k}"), MetaValue::Text(v.to_string()));
                }
                m.insert("DBC".into(), MetaValue::Text(name.clone()));
                s.source = index;
                ds.add_series(s);
                series.push(SigRef { frames: fi, msg: mi, sig: si, list: list.clone() });
                counts.1 += 1;
            }
            counts.0 += 1;
        }
        let entry = MetaValue::Text(name.clone());
        match ds.metadata.get_mut("DBC files") {
            Some(MetaValue::List(l)) => l.push(entry),
            _ => {
                ds.metadata.insert("DBC files".into(), MetaValue::List(vec![entry]));
            }
        }
        Ok(Arc::new(DbcSource { db: db2.clone(), frames: frames.clone(), first, series, times })
            as Arc<dyn Source>)
    })?;
    report.source = source;
    report.messages = counts.0;
    report.signals = counts.1;
    Ok(report)
}

/// DBC files embedded in an MDF file (attachments named `*.dbc`), with their names.
pub fn embedded_dbcs(path: &std::path::Path) -> Result<Vec<(String, Vec<u8>)>> {
    let m = mdf::Mdf::open(path).map_err(|e| Error::format(e.to_string()))?;
    let mut out = Vec::new();
    for (i, a) in m.attachments().iter().enumerate() {
        let is_dbc = a.file_name.to_ascii_lowercase().ends_with(".dbc")
            || a.mime_type.to_ascii_lowercase().contains("dbc");
        if is_dbc {
            if let Ok(bytes) = m.attachment_data(i) {
                let name = std::path::Path::new(&a.file_name)
                    .file_name()
                    .map_or_else(|| a.file_name.clone(), |n| n.to_string_lossy().into_owned());
                out.push((name, bytes));
            }
        }
    }
    m.check().map_err(|e| Error::format(e.to_string()))?;
    Ok(out)
}
