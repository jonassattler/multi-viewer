//! MDF 4.x block structure.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::bytes::Cursor;
use crate::conversion::{formula, Conversion, ConversionKind, Target};
use crate::data::{block_id, block_parts};
use crate::model::*;
use crate::text::{comment_and_properties, Encoding};
use crate::{Error, Result};

/// A data group: where its records are and which channel groups share them.
#[derive(Clone, Debug)]
pub(crate) struct DataGroupInfo {
    pub data: u64,
    pub rec_id_size: u8,
    pub id_after: bool,
    pub groups: Vec<usize>,
    pub comment: String,
    /// MDF 3: the data has no block header; its length follows from the record counts.
    pub v3_len: Option<u64>,
}

pub(crate) struct Parsed {
    pub header: Header,
    pub groups: Vec<Group>,
    pub dgs: Vec<DataGroupInfo>,
    pub attachments: Vec<Attachment>,
    pub events: Vec<Event>,
    pub history: Vec<HistoryEntry>,
    pub warnings: Vec<String>,
}

/// Channels nested deeper than this (structures in structures …) are not followed.
const MAX_NESTING: u32 = 16;
/// Arrays with more elements than this are kept whole instead of split into element channels.
const MAX_ARRAY_ELEMENTS: u64 = 1 << 16;
/// So are those of more dimensions,
const MAX_DIMENSIONS: usize = 16;
/// and those whose elements would have more bytes of texts than this, all together.
const MAX_ARRAY_TEXT: u64 = 1 << 28;

struct P<'a> {
    file: &'a [u8],
    warnings: Vec<String>,
    ccs: HashMap<u64, Arc<Conversion>>,
    sources: HashMap<u64, SourceInfo>,
    /// The channels of a group that were seen, those that could not be read as well.
    seen: HashSet<u64>,
}

pub(crate) fn parse(file: &[u8]) -> Result<Parsed> {
    let mut p = P {
        file,
        warnings: Vec::new(),
        ccs: HashMap::new(),
        sources: HashMap::new(),
        seen: HashSet::new(),
    };
    let (hd_links, hd_data) = block_parts(file, 64, b"##HD")?;
    let link = |i: usize| hd_links.get(i).copied().unwrap_or(0);
    let header = p.header(hd_data, link(5))?;

    let mut groups = Vec::new();
    let mut dgs = Vec::new();
    let mut pending_vlsd: Vec<(usize, usize, u64)> = Vec::new();
    let mut pending_mlsd: Vec<(usize, usize, u64)> = Vec::new();
    let mut pending_master: Vec<(usize, u64)> = Vec::new();
    let mut cg_addr: HashMap<u64, usize> = HashMap::new();
    let mut ch_addrs: Vec<HashMap<u64, usize>> = Vec::new();

    for (dg_addr, dg_links, dg_data) in p.chain(link(0), b"##DG", "data group") {
        let mut c = Cursor::new(dg_data, "DG block");
        let rec_id_size = c.u8().unwrap_or(0);
        if !matches!(rec_id_size, 0 | 1 | 2 | 4 | 8) {
            p.warnings.push(format!(
                "data group at {dg_addr:#x} has {rec_id_size}-byte record IDs; skipped"
            ));
            continue;
        }
        let dg_index = dgs.len();
        let (dg_comment, _) = p.comment(dg_links.get(3).copied().unwrap_or(0));
        let mut info = DataGroupInfo {
            data: dg_links.get(2).copied().unwrap_or(0),
            rec_id_size,
            id_after: false,
            groups: Vec::new(),
            comment: dg_comment,
            v3_len: None,
        };
        let cgs = p.chain(dg_links.get(1).copied().unwrap_or(0), b"##CG", "channel group");
        for (addr, links, data) in cgs {
            let gi = groups.len();
            match p.group(&links, data, dg_index, rec_id_size) {
                Ok((group, addrs, vlsd, mlsd, master)) => {
                    pending_vlsd.extend(vlsd.into_iter().map(|(c, a)| (gi, c, a)));
                    pending_mlsd.extend(mlsd.into_iter().map(|(c, a)| (gi, c, a)));
                    if let Some(m) = master {
                        pending_master.push((gi, m));
                    }
                    cg_addr.insert(addr, gi);
                    ch_addrs.push(addrs);
                    groups.push(group);
                    info.groups.push(gi);
                }
                Err(e) => p.warnings.push(format!("channel group at {addr:#x}: {e}")),
            }
        }
        dgs.push(info);
    }

    for (g, c, addr) in pending_vlsd {
        let target =
            cg_addr.get(&addr).copied().filter(|&t| groups[t].data_group == groups[g].data_group);
        groups[g].channels[c].storage = match target {
            Some(t) => Storage::VlsdGroup(t),
            None => {
                p.warnings.push(format!(
                    "VLSD channel {:?} refers to a channel group that is not in its data group",
                    groups[g].channels[c].name
                ));
                Storage::Empty
            }
        };
    }
    for (g, c, addr) in pending_mlsd {
        groups[g].channels[c].storage = match ch_addrs[g].get(&addr) {
            Some(&len_ch) => Storage::MaxLength(len_ch),
            None => {
                p.warnings.push(format!(
                    "MLSD channel {:?} has no length channel",
                    groups[g].channels[c].name
                ));
                Storage::Record
            }
        };
    }
    for (g, addr) in pending_master {
        groups[g].remote_master = cg_addr.get(&addr).copied();
    }

    let attachments = p.attachments(link(3));
    let events = p.events(link(4));
    let history = p.history(link(1));
    Ok(Parsed { header, groups, dgs, attachments, events, history, warnings: p.warnings })
}

type GroupParts = (Group, HashMap<u64, usize>, Vec<(usize, u64)>, Vec<(usize, u64)>, Option<u64>);

impl<'a> P<'a> {
    /// Follow a linked list of blocks through their first link, guarding against loops.
    fn chain(&mut self, first: u64, id: &[u8; 4], what: &str) -> Vec<(u64, Vec<u64>, &'a [u8])> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut next = first;
        while next != 0 {
            if !seen.insert(next) {
                self.warnings.push(format!("{what} list loops back to {next:#x}"));
                break;
            }
            match block_parts(self.file, next, id) {
                Ok((links, data)) => {
                    let n = links.first().copied().unwrap_or(0);
                    out.push((next, links, data));
                    next = n;
                }
                Err(e) => {
                    self.warnings.push(format!("{what} list broken: {e}"));
                    break;
                }
            }
        }
        out
    }

    /// The text of a TX block, or the XML of an MD block.
    fn text(&mut self, addr: u64) -> String {
        if addr == 0 {
            return String::new();
        }
        let r = block_id(self.file, addr).and_then(|id| match &id {
            b"##TX" | b"##MD" => block_parts(self.file, addr, &id),
            _ => Err(Error::Format(format!("expected a text block at {addr:#x}"))),
        });
        match r {
            Ok((_, data)) => Encoding::Utf8.decode(data),
            Err(e) => {
                self.warnings.push(e.to_string());
                String::new()
            }
        }
    }

    fn comment(&mut self, addr: u64) -> (String, Vec<(String, String)>) {
        let t = self.text(addr);
        comment_and_properties(&t)
    }

    fn header(&mut self, data: &[u8], comment: u64) -> Result<Header> {
        let mut c = Cursor::new(data, "HD block");
        let start = c.u64()?;
        let tz = c.i16()?;
        let dst = c.i16()?;
        let time_flags = c.u8()?;
        let _time_class = c.u8()?;
        let flags = c.u8()?;
        c.skip(1)?;
        let angle = c.f64()?;
        let distance = c.f64()?;
        let (comment, properties) = self.comment(comment);
        let offsets = time_flags & 2 != 0;
        Ok(Header {
            start_time_ns: i64::try_from(start).ok(),
            tz_offset_min: offsets.then_some(tz),
            dst_offset_min: offsets.then_some(dst),
            local_time: time_flags & 1 != 0,
            start_angle_rad: (flags & 1 != 0).then_some(angle),
            start_distance_m: (flags & 2 != 0).then_some(distance),
            comment,
            properties,
        })
    }

    fn group(
        &mut self,
        links: &[u64],
        data: &[u8],
        dg_index: usize,
        rec_id_size: u8,
    ) -> Result<GroupParts> {
        let link = |i: usize| links.get(i).copied().unwrap_or(0);
        let mut c = Cursor::new(data, "CG block");
        let record_id = c.u64()?;
        let cycles = c.u64()?;
        let flags = c.u16()?;
        let sep = c.u16()?;
        c.skip(4)?;
        let data_bytes = c.u32()?;
        let inval_bytes = c.u32()?;
        let name = self.text(link(2));
        let name = comment_and_properties(&name).0;
        let source = self.source(link(3));
        let (comment, properties) = self.comment(link(5));
        let master_link = if links.len() > 6 && flags & 0b1000 != 0 {
            Some(link(6)).filter(|&a| a != 0)
        } else {
            None
        };

        let mut channels = Vec::new();
        let mut addrs = HashMap::new();
        let mut vlsd = Vec::new();
        let mut mlsd = Vec::new();
        if flags & 1 == 0 {
            self.seen.clear();
            self.channels(link(1), &mut channels, &mut addrs, &mut vlsd, &mut mlsd, None, 0);
        }
        let master =
            channels.iter().position(|c: &Channel| c.parent.is_none() && c.kind.is_master());
        let group = Group {
            data_group: dg_index,
            record_id,
            name,
            comment,
            properties,
            source,
            cycles,
            channels,
            master,
            remote_master: None,
            flags,
            path_separator: char::from_u32(sep as u32).filter(|&c| c != '\0'),
            layout: Layout { rec_id_size, id_after: false, data_bytes, inval_bytes },
        };
        Ok((group, addrs, vlsd, mlsd, master_link))
    }

    #[allow(clippy::too_many_arguments)]
    fn channels(
        &mut self,
        first: u64,
        out: &mut Vec<Channel>,
        addrs: &mut HashMap<u64, usize>,
        vlsd: &mut Vec<(usize, u64)>,
        mlsd: &mut Vec<(usize, u64)>,
        parent: Option<usize>,
        depth: u32,
    ) {
        if depth > MAX_NESTING {
            self.warnings.push("channel compositions nest too deeply; inner levels skipped".into());
            return;
        }
        let mut next = first;
        while next != 0 {
            if !self.seen.insert(next) {
                self.warnings.push(format!("channel list loops back to {next:#x}"));
                break;
            }
            let (links, data) = match block_parts(self.file, next, b"##CN") {
                Ok(x) => x,
                Err(e) => {
                    self.warnings.push(format!("channel list broken: {e}"));
                    break;
                }
            };
            let idx = out.len();
            match self.channel(&links, data) {
                Ok((mut ch, pending)) => {
                    addrs.insert(next, idx);
                    ch.parent = parent;
                    match pending {
                        Pending::None => {}
                        Pending::Vlsd(a) => vlsd.push((idx, a)),
                        Pending::Mlsd(a) => mlsd.push((idx, a)),
                    }
                    out.push(ch);
                    if let Some(p) = parent {
                        out[p].children.push(idx);
                    }
                    let comp = links.get(1).copied().unwrap_or(0);
                    if comp != 0 {
                        match block_id(self.file, comp) {
                            Ok(id) if &id == b"##CN" => {
                                self.channels(comp, out, addrs, vlsd, mlsd, Some(idx), depth + 1)
                            }
                            Ok(id) if &id == b"##CA" => self.array(comp, out, idx),
                            Ok(id) => self.warnings.push(format!(
                                "channel {:?} is composed of a {} block",
                                out[idx].name,
                                String::from_utf8_lossy(&id)
                            )),
                            Err(e) => self.warnings.push(e.to_string()),
                        }
                    }
                }
                Err(e) => self.warnings.push(format!("channel at {next:#x}: {e}")),
            }
            next = links.first().copied().unwrap_or(0);
        }
    }

    fn channel(&mut self, links: &[u64], data: &[u8]) -> Result<(Channel, Pending)> {
        let link = |i: usize| links.get(i).copied().unwrap_or(0);
        let mut c = Cursor::new(data, "CN block");
        let kind = c.u8()?;
        let sync = c.u8()?;
        let dtype = c.u8()?;
        let bit_offset = c.u8()?;
        let byte_offset = c.u32()?;
        let bit_count = c.u32()?;
        let flags = c.u32()?;
        let inval_pos = c.u32()?;
        let precision = c.u8()?;
        c.skip(1)?;
        let _attachments = c.u16()?;
        let range = c.opt(16, |c| Ok((c.f64()?, c.f64()?)));
        let limits = c.opt(16, |c| Ok((c.f64()?, c.f64()?)));
        let limits_ext = c.opt(16, |c| Ok((c.f64()?, c.f64()?)));

        let mut ch = Channel::new(self.text(link(2)));
        ch.kind = match kind {
            0 => ChannelKind::Value,
            1 => ChannelKind::Vlsd,
            2 => ChannelKind::Master,
            3 => ChannelKind::VirtualMaster,
            4 => ChannelKind::Sync,
            5 => ChannelKind::Mlsd,
            6 => ChannelKind::VirtualData,
            k => ChannelKind::Other(k),
        };
        ch.sync = sync_kind(sync);
        ch.data_type = data_type(dtype);
        ch.byte_offset = byte_offset;
        ch.bit_offset = bit_offset;
        ch.bit_count = bit_count;
        ch.flags = flags;
        ch.invalidation_bit = (flags & 0b10 != 0).then_some(inval_pos);
        ch.precision = (flags & 0b100 != 0).then_some(precision);
        ch.value_range = range.filter(|_| flags & 0b1000 != 0);
        ch.limits = limits.filter(|_| flags & 0b1_0000 != 0);
        ch.limits_ext = limits_ext.filter(|_| flags & 0b10_0000 != 0);
        ch.source = self.source(link(3));
        ch.conversion = self.conversion(link(4), 0);
        let (comment, properties) = self.comment(link(7));
        ch.comment = comment;
        ch.display_name = properties
            .iter()
            .find(|(k, _)| k == "names.display" || k == "names.display_name")
            .map(|(_, v)| v.clone());
        ch.properties = properties;
        let unit_text = self.text(link(6));
        ch.unit = comment_and_properties(&unit_text).0;
        if link(6) == 0 {
            if let Some(cc) = &ch.conversion {
                ch.unit = cc.unit.clone();
            }
        }
        let data = link(5);
        let mut pending = Pending::None;
        ch.storage = match ch.kind {
            ChannelKind::Vlsd => {
                if data == 0 {
                    Storage::Empty
                } else if block_id(self.file, data)? == *b"##CG" {
                    pending = Pending::Vlsd(data);
                    Storage::Empty
                } else {
                    Storage::SignalData(data)
                }
            }
            ChannelKind::Mlsd if data != 0 => {
                pending = Pending::Mlsd(data);
                Storage::Record
            }
            ChannelKind::VirtualMaster | ChannelKind::VirtualData => Storage::Virtual,
            _ => Storage::Record,
        };
        Ok((ch, pending))
    }

    /// Split a channel array into one channel per element.
    fn array(&mut self, addr: u64, out: &mut Vec<Channel>, parent: usize) {
        let info = match self.array_info(addr) {
            Ok(x) => x,
            Err(e) => {
                self.warnings.push(format!("array of channel {:?}: {e}", out[parent].name));
                return;
            }
        };
        let (info, storage, nested) = info;
        let count: u64 =
            info.dims.iter().try_fold(1u64, |a, &d| a.checked_mul(d)).unwrap_or(u64::MAX);
        let name = out[parent].name.clone();
        out[parent].array = Some(info.clone());
        if nested {
            self.warnings
                .push(format!("array {name:?} has nested arrays; only the outer one is split"));
        }
        if storage != 0 {
            self.warnings.push(format!(
                "array {name:?} is stored as a channel or data group template; not split"
            ));
            return;
        }
        if count > MAX_ARRAY_ELEMENTS {
            self.warnings.push(format!("array {name:?} has {count} elements; kept whole"));
            return;
        }
        if info.dims.len() > MAX_DIMENSIONS {
            let n = info.dims.len();
            self.warnings.push(format!("array {name:?} has {n} dimensions; kept whole"));
            return;
        }
        let inverse = info.flags & (1 << 6) != 0;
        let mut base = out[parent].clone();
        let of_all = |bytes: usize| (bytes as u64).saturating_mul(count);
        if of_all(base.name.len() + base.unit.len()) > MAX_ARRAY_TEXT {
            self.warnings.push("an array with a very long name is kept whole".into());
            return;
        }
        // What is long is only said of the array itself.
        if of_all(about(&base)) > MAX_ARRAY_TEXT {
            base.comment = String::new();
            base.properties = Vec::new();
            base.source = None;
        }
        for k in 0..count {
            // Element index in row-major order, then its position in storage order.
            let mut rem = k;
            let mut index = vec![0u64; info.dims.len()];
            for (d, &size) in info.dims.iter().enumerate().rev() {
                index[d] = rem % size.max(1);
                rem /= size.max(1);
            }
            let linear = if inverse {
                index.iter().zip(&info.dims).rev().fold(0u64, |acc, (&i, &d)| acc * d + i)
            } else {
                index.iter().zip(&info.dims).fold(0u64, |acc, (&i, &d)| acc * d + i)
            };
            let offset = base.byte_offset as i64 + info.byte_offset_base as i64 * linear as i64;
            let Ok(offset) = u32::try_from(offset) else {
                self.warnings.push(format!("array {name:?}: element {k} lies before its record"));
                continue;
            };
            let mut el = base.clone();
            el.name =
                format!("{name}{}", index.iter().map(|i| format!("[{i}]")).collect::<String>());
            el.byte_offset = offset;
            el.invalidation_bit = base.invalidation_bit.and_then(|b| {
                info.inval_bit_base.checked_mul(linear as u32).and_then(|o| b.checked_add(o))
            });
            el.parent = Some(parent);
            el.children = Vec::new();
            el.array = Some(ArrayInfo { index, ..info.clone() });
            el.kind = ChannelKind::Value;
            let idx = out.len();
            out.push(el);
            out[parent].children.push(idx);
        }
    }

    fn array_info(&mut self, addr: u64) -> Result<(ArrayInfo, u8, bool)> {
        let (links, data) = block_parts(self.file, addr, b"##CA")?;
        let mut c = Cursor::new(data, "CA block");
        let kind = c.u8()?;
        let storage = c.u8()?;
        let ndim = c.u16()? as usize;
        let flags = c.u32()?;
        let byte_offset_base = c.i32()?;
        let inval_bit_base = c.u32()?;
        let mut dims = Vec::with_capacity(ndim.min(64));
        for _ in 0..ndim {
            dims.push(c.u64()?);
        }
        let mut axes = Vec::new();
        if flags & (1 << 5) != 0 {
            for &d in &dims {
                let mut axis = Vec::new();
                for _ in 0..d.min(1 << 20) {
                    axis.push(c.f64()?);
                }
                axes.push(axis);
            }
        }
        let nested = links.first().is_some_and(|&a| a != 0);
        Ok((
            ArrayInfo {
                dims,
                index: Vec::new(),
                kind,
                flags,
                byte_offset_base,
                inval_bit_base,
                axes: Arc::new(axes),
            },
            storage,
            nested,
        ))
    }

    fn source(&mut self, addr: u64) -> Option<SourceInfo> {
        if addr == 0 {
            return None;
        }
        if let Some(s) = self.sources.get(&addr) {
            return Some(s.clone());
        }
        let (links, data) = match block_parts(self.file, addr, b"##SI") {
            Ok(x) => x,
            Err(e) => {
                self.warnings.push(e.to_string());
                return None;
            }
        };
        let link = |i: usize| links.get(i).copied().unwrap_or(0);
        let mut c = Cursor::new(data, "SI block");
        let kind = c.u8().unwrap_or(0);
        let bus = c.u8().unwrap_or(0);
        let flags = c.u8().unwrap_or(0);
        let name = self.text(link(0));
        let path = self.text(link(1));
        let (comment, properties) = self.comment(link(2));
        let s = SourceInfo {
            name: comment_and_properties(&name).0,
            path: comment_and_properties(&path).0,
            comment,
            kind: match kind {
                1 => SourceKind::Ecu,
                2 => SourceKind::Bus,
                3 => SourceKind::Io,
                4 => SourceKind::Tool,
                5 => SourceKind::User,
                _ => SourceKind::Other,
            },
            bus: match bus {
                0 => BusType::None,
                2 => BusType::Can,
                3 => BusType::Lin,
                4 => BusType::Most,
                5 => BusType::FlexRay,
                6 => BusType::KLine,
                7 => BusType::Ethernet,
                8 => BusType::Usb,
                _ => BusType::Other,
            },
            simulated: flags & 1 != 0,
            properties,
        };
        self.sources.insert(addr, s.clone());
        Some(s)
    }

    fn conversion(&mut self, addr: u64, depth: u32) -> Option<Arc<Conversion>> {
        if addr == 0 {
            return None;
        }
        if let Some(c) = self.ccs.get(&addr) {
            return Some(c.clone());
        }
        if depth > MAX_NESTING {
            self.warnings.push("conversions nest too deeply".into());
            return None;
        }
        // Guard against a conversion referring to itself while it is being read.
        self.ccs.insert(
            addr,
            Arc::new(Conversion::new(ConversionKind::Unsupported("recursive conversion".into()))),
        );
        let cc = match self.read_cc(addr, depth) {
            Ok(c) => Arc::new(c),
            Err(e) => {
                self.warnings.push(format!("conversion at {addr:#x}: {e}"));
                Arc::new(Conversion::new(ConversionKind::Unsupported(e.to_string())))
            }
        };
        self.ccs.insert(addr, cc.clone());
        Some(cc)
    }

    fn read_cc(&mut self, addr: u64, depth: u32) -> Result<Conversion> {
        let (links, data) = block_parts(self.file, addr, b"##CC")?;
        let link = |i: usize| links.get(i).copied().unwrap_or(0);
        let mut c = Cursor::new(data, "CC block");
        let kind = c.u8()?;
        let precision = c.u8()?;
        let flags = c.u16()?;
        let ref_count = c.u16()? as usize;
        let val_count = c.u16()? as usize;
        let pmin = c.f64()?;
        let pmax = c.f64()?;
        let raw_vals: Vec<[u8; 8]> = (0..val_count)
            .map(|_| c.take(8).map(|b| b.try_into().expect("8 bytes")))
            .collect::<Result<_>>()?;
        let vals: Vec<f64> = raw_vals.iter().map(|b| f64::from_le_bytes(*b)).collect();
        let refs: Vec<u64> = links.iter().skip(4).take(ref_count).copied().collect();
        let name = self.text(link(0));
        let unit = self.text(link(1));
        let (comment, _) = self.comment(link(2));
        let need = |n: usize, what: &str| -> Result<()> {
            if vals.len() < n {
                return Err(Error::Format(format!(
                    "{what} conversion needs {n} values, has {}",
                    vals.len()
                )));
            }
            Ok(())
        };
        let kind = match kind {
            0 => ConversionKind::Identity,
            1 => {
                need(2, "linear")?;
                ConversionKind::Linear { a: vals[1], b: vals[0] }
            }
            2 => {
                need(6, "rational")?;
                ConversionKind::Rational(vals[..6].try_into().expect("six values"))
            }
            3 => {
                let text = refs.first().map(|&r| self.text(r)).unwrap_or_default();
                formula(&comment_and_properties(&text).0)
            }
            4 | 5 => {
                let pairs = vals.as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).collect();
                if kind == 4 {
                    ConversionKind::TableInterp(pairs)
                } else {
                    ConversionKind::Table(pairs)
                }
            }
            6 => {
                need(1, "range to value")?;
                let n = (vals.len() - 1) / 3;
                ConversionKind::RangeToValue {
                    ranges: vals[..3 * n]
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|t| (t[0], t[1], t[2]))
                        .collect(),
                    default: vals[3 * n],
                }
            }
            7 => {
                let mut entries = Vec::new();
                for (i, &k) in vals.iter().enumerate() {
                    entries.push((k, self.target(refs.get(i).copied().unwrap_or(0), depth, false)));
                }
                let default = self.target(refs.get(vals.len()).copied().unwrap_or(0), depth, true);
                ConversionKind::ValueToText { entries, default }
            }
            8 => {
                let n = vals.len() / 2;
                let mut entries = Vec::new();
                for i in 0..n {
                    let t = self.target(refs.get(i).copied().unwrap_or(0), depth, false);
                    entries.push((vals[2 * i], vals[2 * i + 1], t));
                }
                let default = self.target(refs.get(n).copied().unwrap_or(0), depth, true);
                ConversionKind::RangeToText { entries, default }
            }
            9 => {
                need(1, "text to value")?;
                let n = vals.len() - 1;
                let mut entries = Vec::new();
                for (i, &v) in vals.iter().take(n).enumerate() {
                    let key = refs.get(i).map(|&r| self.text(r)).unwrap_or_default();
                    entries.push((key, v));
                }
                ConversionKind::TextToValue { entries, default: vals[n] }
            }
            10 => {
                let n = refs.len().saturating_sub(1) / 2;
                let mut entries = Vec::new();
                for i in 0..n {
                    let key = self.text(refs[2 * i]);
                    let out = (refs[2 * i + 1] != 0).then(|| self.text(refs[2 * i + 1]));
                    entries.push((key, out));
                }
                let default = refs.get(2 * n).copied().filter(|&a| a != 0).map(|a| self.text(a));
                ConversionKind::TextToText { entries, default }
            }
            11 => {
                let mut parts = Vec::new();
                for (i, b) in raw_vals.iter().enumerate() {
                    let mask = u64::from_le_bytes(*b);
                    let part = refs.get(i).copied().and_then(|r| self.conversion(r, depth + 1));
                    match part {
                        Some(cc) => parts.push((mask, cc)),
                        None => self
                            .warnings
                            .push(format!("bitfield conversion at {addr:#x} lacks part {i}")),
                    }
                }
                ConversionKind::Bitfield(parts)
            }
            k => ConversionKind::Unsupported(format!("conversion type {k}")),
        };
        Ok(Conversion {
            name: comment_and_properties(&name).0,
            unit: comment_and_properties(&unit).0,
            comment,
            phys_range: (flags & 2 != 0).then_some((pmin, pmax)),
            precision: (flags & 1 != 0).then_some(precision),
            kind,
        })
    }

    /// A table entry: text, a nested conversion, or (nil) the raw value.
    fn target(&mut self, addr: u64, depth: u32, is_default: bool) -> Target {
        if addr == 0 {
            return if is_default { Target::Identity } else { Target::Text(String::new()) };
        }
        match block_id(self.file, addr) {
            Ok(id) if &id == b"##CC" => match self.conversion(addr, depth + 1) {
                Some(cc) => Target::Conversion(cc),
                None => Target::Identity,
            },
            Ok(_) => {
                let t = self.text(addr);
                Target::Text(comment_and_properties(&t).0)
            }
            Err(e) => {
                self.warnings.push(e.to_string());
                Target::Identity
            }
        }
    }

    fn attachments(&mut self, first: u64) -> Vec<Attachment> {
        let mut out = Vec::new();
        for (addr, links, data) in self.chain(first, b"##AT", "attachment") {
            let link = |i: usize| links.get(i).copied().unwrap_or(0);
            let mut c = Cursor::new(data, "AT block");
            let r = (|| -> Result<_> {
                let flags = c.u16()?;
                let _creator = c.u16()?;
                c.skip(4)?;
                let md5: [u8; 16] = c.take(16)?.try_into().expect("16 bytes");
                let original_size = c.u64()?;
                let embedded_size = c.u64()?;
                Ok((flags, md5, original_size, embedded_size, c.pos()))
            })();
            let Ok((flags, md5, original_size, embedded_size, pos)) = r else {
                self.warnings.push(format!("attachment at {addr:#x} is truncated"));
                continue;
            };
            let file_name = self.text(link(1));
            let mime_type = self.text(link(2));
            let (comment, _) = self.comment(link(3));
            out.push(Attachment {
                file_name,
                mime_type,
                comment,
                embedded: flags & 1 != 0,
                compressed: flags & 2 != 0,
                md5: (flags & 4 != 0).then_some(md5),
                original_size,
                data_offset: addr + 24 + 8 * links.len() as u64 + pos as u64,
                data_len: embedded_size,
            });
        }
        out
    }

    fn events(&mut self, first: u64) -> Vec<Event> {
        let mut out = Vec::new();
        let mut parents = Vec::new();
        let mut index = HashMap::new();
        for (addr, links, data) in self.chain(first, b"##EV", "event") {
            let link = |i: usize| links.get(i).copied().unwrap_or(0);
            let mut c = Cursor::new(data, "EV block");
            let r = (|| -> Result<_> {
                let kind = c.u8()?;
                let sync = c.u8()?;
                let range_type = c.u8()?;
                let cause = c.u8()?;
                let _flags = c.u8()?;
                c.skip(3)?;
                let _scopes = c.u32()?;
                let _attachments = c.u16()?;
                let _creator = c.u16()?;
                let base = c.i64()?;
                let factor = c.f64()?;
                Ok((kind, sync, range_type, cause, base as f64 * factor))
            })();
            let Ok((kind, sync, range_type, cause, value)) = r else {
                self.warnings.push(format!("event at {addr:#x} is truncated"));
                continue;
            };
            let name = self.text(link(3));
            let (comment, _) = self.comment(link(4));
            index.insert(addr, out.len());
            parents.push(link(1));
            out.push(Event {
                name,
                comment,
                kind,
                sync: sync_kind(sync),
                range_type,
                cause,
                value,
                parent: None,
            });
        }
        for (e, p) in out.iter_mut().zip(parents) {
            e.parent = index.get(&p).copied();
        }
        out
    }

    fn history(&mut self, first: u64) -> Vec<HistoryEntry> {
        let mut out = Vec::new();
        for (_, links, data) in self.chain(first, b"##FH", "file history") {
            let mut c = Cursor::new(data, "FH block");
            let time = c.u64().unwrap_or(0);
            let (comment, properties) = self.comment(links.get(1).copied().unwrap_or(0));
            out.push(HistoryEntry { time_ns: time as i64, comment, properties });
        }
        out
    }
}

/// How many bytes the texts take that say something about a channel.
fn about(ch: &Channel) -> usize {
    let all =
        |list: &[(String, String)]| list.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>();
    let source = ch
        .source
        .as_ref()
        .map_or(0, |s| s.name.len() + s.path.len() + s.comment.len() + all(&s.properties));
    ch.comment.len() + all(&ch.properties) + source
}

enum Pending {
    None,
    Vlsd(u64),
    Mlsd(u64),
}

fn sync_kind(s: u8) -> SyncKind {
    match s {
        0 => SyncKind::None,
        1 => SyncKind::Time,
        2 => SyncKind::Angle,
        3 => SyncKind::Distance,
        4 => SyncKind::Index,
        k => SyncKind::Other(k),
    }
}

fn data_type(t: u8) -> DataType {
    match t {
        0 => DataType::UInt { big_endian: false },
        1 => DataType::UInt { big_endian: true },
        2 => DataType::Int { big_endian: false },
        3 => DataType::Int { big_endian: true },
        4 => DataType::Float { big_endian: false },
        5 => DataType::Float { big_endian: true },
        6 => DataType::Text(Encoding::Latin1),
        7 => DataType::Text(Encoding::Utf8),
        8 => DataType::Text(Encoding::Utf16Le),
        9 => DataType::Text(Encoding::Utf16Be),
        10 => DataType::Bytes,
        11 => DataType::MimeSample,
        12 => DataType::MimeStream,
        13 => DataType::CanOpenDate,
        14 => DataType::CanOpenTime,
        15 => DataType::Complex { big_endian: false },
        16 => DataType::Complex { big_endian: true },
        t => DataType::Unsupported(t as u16),
    }
}
