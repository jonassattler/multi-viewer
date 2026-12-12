//! Writers for MDF 4 and MDF 3 files, made to exercise readers.
//!
//! They lay out data in the ways the standard allows and common writers rarely use: values at
//! any bit position in either byte order, unsorted data groups, data lists that split records
//! across blocks, compressed and transposed blocks, VLSD channel groups, MLSD channels, MDF 4.2
//! column storage, unfinalised files. Records are given as bytes; [`put_bits`] packs values into
//! them.

use std::io::Write as _;

/// Write `value` into bits `bit_offset .. bit_offset + bit_count` at `byte_offset` of `rec`.
/// Big-endian values are laid out as the reader expects (see `decode::extract`).
pub fn put_bits(
    rec: &mut [u8],
    byte_offset: usize,
    bit_offset: u32,
    bit_count: u32,
    big_endian: bool,
    value: u64,
) {
    let n = (bit_offset + bit_count).div_ceil(8) as usize;
    let bytes = &mut rec[byte_offset..byte_offset + n];
    let mut raw: u128 = if big_endian {
        bytes.iter().fold(0u128, |acc, &b| (acc << 8) | b as u128)
    } else {
        bytes.iter().rev().fold(0u128, |acc, &b| (acc << 8) | b as u128)
    };
    let mask = if bit_count >= 64 { u64::MAX as u128 } else { (1u128 << bit_count) - 1 };
    raw &= !(mask << bit_offset);
    raw |= (value as u128 & mask) << bit_offset;
    for i in 0..n {
        let byte = (raw >> (8 * i)) as u8;
        if big_endian {
            bytes[n - 1 - i] = byte;
        } else {
            bytes[i] = byte;
        }
    }
}

/// Compression of a data block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zip {
    Deflate,
    /// Deflate after transposing records of the given width (the zip parameter).
    Transposed(u32),
}

/// How a data group's bytes are stored.
#[derive(Clone, Debug, PartialEq)]
pub enum DataLayout {
    /// One DT block.
    Single,
    /// DT or DZ blocks of `block_size` bytes (records may straddle them) in DL lists of
    /// `per_list` blocks each (0: one list), optionally behind an HL block.
    List { block_size: usize, zip: Option<Zip>, per_list: usize, header_list: bool },
    /// MDF 4.2 column storage: an LD list of DV value blocks and DI invalidation blocks, each
    /// holding `per_block` records. Only for data groups with one channel group.
    Column { per_block: usize },
}

/// A conversion to write.
#[derive(Clone, Debug, PartialEq)]
pub enum Cc {
    Linear {
        a: f64,
        b: f64,
    },
    Rational([f64; 6]),
    Formula(String),
    TableInterp(Vec<(f64, f64)>),
    Table(Vec<(f64, f64)>),
    RangeToValue(Vec<(f64, f64, f64)>, f64),
    ValueToText(Vec<(f64, CcRef)>, CcRef),
    RangeToText(Vec<(f64, f64, CcRef)>, CcRef),
    TextToValue(Vec<(String, f64)>, f64),
    TextToText(Vec<(String, Option<String>)>, Option<String>),
    /// Masks and the (named) conversion of each.
    Bitfield(Vec<(u64, Option<String>, Cc)>),
    /// A conversion with a unit of its own.
    WithUnit(String, Box<Cc>),
}

/// A table entry of a text conversion.
#[derive(Clone, Debug, PartialEq)]
pub enum CcRef {
    Text(String),
    Conv(Box<Cc>),
    Nil,
}

/// Where a channel's values are when they are not in the record.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Signal {
    #[default]
    Record,
    /// VLSD values in signal data, split into blocks of `block_size` bytes (0: one SD block),
    /// optionally compressed. The record holds 8-byte offsets.
    SignalData { values: Vec<Vec<u8>>, block_size: usize, zip: bool },
    /// VLSD values in the records of channel group `index` of the same data group.
    VlsdGroup(usize),
    /// MLSD: the byte count is channel `index` of the same group.
    MaxLength(usize),
}

/// A channel to write; offsets refer to the record after its ID.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelSpec {
    pub name: String,
    pub unit: String,
    pub comment: String,
    pub kind: u8,
    pub sync: u8,
    pub data_type: u8,
    pub bit_offset: u8,
    pub byte_offset: u32,
    pub bit_count: u32,
    pub flags: u32,
    pub inval_bit: u32,
    pub conversion: Option<Cc>,
    pub signal: Signal,
    pub members: Vec<ChannelSpec>,
    pub array: Option<ArraySpec>,
    pub source: Option<SourceSpec>,
}

impl ChannelSpec {
    pub fn new(name: &str, data_type: u8, byte_offset: u32, bit_count: u32) -> ChannelSpec {
        ChannelSpec { name: name.into(), data_type, byte_offset, bit_count, ..Default::default() }
    }

    /// A time master channel: f64 seconds at `byte_offset`.
    pub fn time(byte_offset: u32) -> ChannelSpec {
        ChannelSpec {
            name: "t".into(),
            unit: "s".into(),
            kind: 2,
            sync: 1,
            data_type: 4,
            byte_offset,
            bit_count: 64,
            ..Default::default()
        }
    }

    pub fn invalid_bit(mut self, bit: u32) -> ChannelSpec {
        self.flags |= 0b10;
        self.inval_bit = bit;
        self
    }
}

/// A channel array (CA block) of the elements described by its channel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArraySpec {
    pub dims: Vec<u64>,
    pub byte_offset_base: i32,
    pub inval_bit_base: u32,
    /// Column-major element order (`ca_flags` bit 6).
    pub inverse: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceSpec {
    pub name: String,
    pub path: String,
    pub kind: u8,
    pub bus: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupSpec {
    pub name: String,
    pub comment: String,
    pub record_id: u64,
    pub data_bytes: u32,
    pub inval_bytes: u32,
    pub channels: Vec<ChannelSpec>,
    /// Each record's data and invalidation bytes (`data_bytes + inval_bytes` long); for a VLSD
    /// group, each value's bytes.
    pub records: Vec<Vec<u8>>,
    pub vlsd: bool,
    /// Written as the cycle count instead of the number of records.
    pub cycles: Option<u64>,
    pub source: Option<SourceSpec>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DataGroupSpec {
    pub rec_id_size: u8,
    pub groups: Vec<GroupSpec>,
    pub layout: DataLayout,
}

impl DataGroupSpec {
    pub fn sorted(group: GroupSpec) -> DataGroupSpec {
        DataGroupSpec { rec_id_size: 0, groups: vec![group], layout: DataLayout::Single }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttachmentSpec {
    pub file_name: String,
    pub mime: String,
    /// Embedded bytes; `None` refers to the external file `file_name`.
    pub data: Option<Vec<u8>>,
    pub compress: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventSpec {
    pub name: String,
    pub kind: u8,
    pub sync: u8,
    pub base: i64,
    pub factor: f64,
    /// Index of the parent event.
    pub parent: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileSpec {
    /// 400, 410, 420.
    pub version: u16,
    pub start_time_ns: u64,
    pub tz_offset_min: Option<i16>,
    /// The header comment, as MD XML.
    pub comment: Option<String>,
    pub data_groups: Vec<DataGroupSpec>,
    pub attachments: Vec<AttachmentSpec>,
    pub events: Vec<EventSpec>,
    /// Write an unfinalised file with these ID flags.
    pub unfinalized: Option<u16>,
}

impl Default for FileSpec {
    fn default() -> FileSpec {
        FileSpec {
            version: 410,
            start_time_ns: 1_700_000_000_000_000_000,
            tz_offset_min: None,
            comment: None,
            data_groups: Vec::new(),
            attachments: Vec::new(),
            events: Vec::new(),
            unfinalized: None,
        }
    }
}

struct W {
    buf: Vec<u8>,
}

impl W {
    fn align(&mut self) {
        while !self.buf.len().is_multiple_of(8) {
            self.buf.push(0);
        }
    }

    fn block(&mut self, id: &[u8; 4], links: &[u64], data: &[u8]) -> u64 {
        self.align();
        let addr = self.buf.len() as u64;
        self.buf.extend_from_slice(id);
        self.buf.extend_from_slice(&[0; 4]);
        let len = 24 + 8 * links.len() + data.len();
        self.buf.extend_from_slice(&(len as u64).to_le_bytes());
        self.buf.extend_from_slice(&(links.len() as u64).to_le_bytes());
        for l in links {
            self.buf.extend_from_slice(&l.to_le_bytes());
        }
        self.buf.extend_from_slice(data);
        addr
    }

    fn patch(&mut self, block: u64, link: usize, value: u64) {
        let at = block as usize + 24 + 8 * link;
        self.buf[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn tx(&mut self, s: &str) -> u64 {
        if s.is_empty() {
            return 0;
        }
        let mut d = s.as_bytes().to_vec();
        d.push(0);
        self.block(b"##TX", &[], &d)
    }

    fn md(&mut self, s: &str) -> u64 {
        if s.is_empty() {
            return 0;
        }
        let mut d = s.as_bytes().to_vec();
        d.push(0);
        self.block(b"##MD", &[], &d)
    }

    fn data_block(&mut self, kind: &[u8; 2], bytes: &[u8], zip: Option<Zip>) -> u64 {
        let Some(zip) = zip else {
            let id = [b'#', b'#', kind[0], kind[1]];
            return self.block(&id, &[], bytes);
        };
        let (ztype, param, payload) = match zip {
            Zip::Deflate => (0u8, 0u32, bytes.to_vec()),
            Zip::Transposed(cols) => (1, cols, transpose(bytes, cols as usize)),
        };
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(&payload).expect("writing to memory");
        let z = enc.finish().expect("writing to memory");
        let mut d = Vec::new();
        d.extend_from_slice(kind);
        d.push(ztype);
        d.push(0);
        d.extend_from_slice(&param.to_le_bytes());
        d.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        d.extend_from_slice(&(z.len() as u64).to_le_bytes());
        d.extend_from_slice(&z);
        self.block(b"##DZ", &[], &d)
    }

    /// `bytes` as a list of blocks; returns the address to link.
    fn list(
        &mut self,
        kind: &[u8; 2],
        bytes: &[u8],
        block_size: usize,
        zip: Option<Zip>,
        per_list: usize,
        hl: bool,
    ) -> u64 {
        let block_size = block_size.max(1);
        let mut items = Vec::new();
        for chunk in bytes.chunks(block_size) {
            items.push((self.data_block(kind, chunk, zip), chunk.len()));
        }
        if items.is_empty() {
            items.push((self.data_block(kind, &[], zip), 0));
        }
        let per = if per_list == 0 { items.len() } else { per_list };
        let mut first = 0;
        let mut prev: Option<u64> = None;
        let mut offset = 0u64;
        for part in items.chunks(per) {
            let mut links = vec![0u64];
            links.extend(part.iter().map(|p| p.0));
            let mut d = vec![0u8; 4];
            d.extend_from_slice(&(part.len() as u32).to_le_bytes());
            for p in part {
                d.extend_from_slice(&offset.to_le_bytes());
                offset += p.1 as u64;
            }
            let dl = self.block(b"##DL", &links, &d);
            match prev {
                Some(p) => self.patch(p, 0, dl),
                None => first = dl,
            }
            prev = Some(dl);
        }
        if hl {
            let mut d = Vec::new();
            d.extend_from_slice(&0u16.to_le_bytes());
            d.push(if zip.is_some() { 1 } else { 0 });
            d.extend_from_slice(&[0; 5]);
            return self.block(b"##HL", &[first], &d);
        }
        first
    }
}

/// Store `data` column by column: the leading whole records of width `cols` transposed.
pub fn transpose(data: &[u8], cols: usize) -> Vec<u8> {
    if cols <= 1 {
        return data.to_vec();
    }
    let lines = data.len() / cols;
    let mut out = Vec::with_capacity(data.len());
    for c in 0..cols {
        for l in 0..lines {
            out.push(data[l * cols + c]);
        }
    }
    out.extend_from_slice(&data[lines * cols..]);
    out
}

/// Serialise an MDF 4 file.
pub fn write(spec: &FileSpec) -> Vec<u8> {
    let mut w = W { buf: Vec::new() };
    let mut id = Vec::new();
    id.extend_from_slice(if spec.unfinalized.is_some() { b"UnFinMF " } else { b"MDF     " });
    id.extend_from_slice(
        format!("{}.{:02}    ", spec.version / 100, spec.version % 100).as_bytes(),
    );
    id.extend_from_slice(b"mdf-rs  ");
    id.extend_from_slice(&[0; 4]);
    id.extend_from_slice(&spec.version.to_le_bytes());
    id.resize(60, 0);
    id.extend_from_slice(&spec.unfinalized.unwrap_or(0).to_le_bytes());
    id.extend_from_slice(&0u16.to_le_bytes());
    w.buf = id;

    let mut hd = Vec::new();
    hd.extend_from_slice(&spec.start_time_ns.to_le_bytes());
    hd.extend_from_slice(&spec.tz_offset_min.unwrap_or(0).to_le_bytes());
    hd.extend_from_slice(&0i16.to_le_bytes());
    hd.push(if spec.tz_offset_min.is_some() { 2 } else { 0 });
    hd.extend_from_slice(&[0; 3]);
    hd.extend_from_slice(&0f64.to_le_bytes());
    hd.extend_from_slice(&0f64.to_le_bytes());
    let hd_addr = w.block(b"##HD", &[0; 6], &hd);
    debug_assert_eq!(hd_addr, 64);
    if let Some(c) = &spec.comment {
        let md = w.md(c);
        w.patch(hd_addr, 5, md);
    }

    let fh_comment = w.md("<FHcomment><TX>written by the mdf crate's test writer</TX><tool_id>mdf-rs</tool_id><tool_vendor>-</tool_vendor><tool_version>0</tool_version></FHcomment>");
    let mut fh = Vec::new();
    fh.extend_from_slice(&spec.start_time_ns.to_le_bytes());
    fh.extend_from_slice(&[0; 8]);
    let fh_addr = w.block(b"##FH", &[0, fh_comment], &fh);
    w.patch(hd_addr, 1, fh_addr);

    let mut prev_dg: Option<u64> = None;
    for dg in &spec.data_groups {
        let addr = write_dg(&mut w, dg, spec.version);
        match prev_dg {
            Some(p) => w.patch(p, 0, addr),
            None => w.patch(hd_addr, 0, addr),
        }
        prev_dg = Some(addr);
    }

    let mut prev_at: Option<u64> = None;
    for at in &spec.attachments {
        let name = w.tx(&at.file_name);
        let mime = w.tx(&at.mime);
        let mut d = Vec::new();
        let (flags, payload, orig) = match &at.data {
            Some(bytes) if at.compress => {
                let mut enc =
                    flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                enc.write_all(bytes).expect("memory");
                (3u16, enc.finish().expect("memory"), bytes.len())
            }
            Some(bytes) => (1u16, bytes.clone(), bytes.len()),
            None => (0u16, Vec::new(), 0),
        };
        d.extend_from_slice(&flags.to_le_bytes());
        d.extend_from_slice(&[0; 6]);
        d.extend_from_slice(&[0; 16]);
        d.extend_from_slice(&(orig as u64).to_le_bytes());
        d.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        d.extend_from_slice(&payload);
        let addr = w.block(b"##AT", &[0, name, mime, 0], &d);
        match prev_at {
            Some(p) => w.patch(p, 0, addr),
            None => w.patch(hd_addr, 3, addr),
        }
        prev_at = Some(addr);
    }

    let mut ev_addrs = Vec::new();
    for ev in &spec.events {
        let name = w.tx(&ev.name);
        let mut d = vec![ev.kind, ev.sync, 0, 0, 0, 0, 0, 0];
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(&0u16.to_le_bytes());
        d.extend_from_slice(&0u16.to_le_bytes());
        d.extend_from_slice(&ev.base.to_le_bytes());
        d.extend_from_slice(&ev.factor.to_le_bytes());
        let parent = ev.parent.and_then(|p| ev_addrs.get(p).copied()).unwrap_or(0);
        let addr = w.block(b"##EV", &[0, parent, 0, name, 0], &d);
        match ev_addrs.last() {
            Some(&p) => w.patch(p, 0, addr),
            None => w.patch(hd_addr, 4, addr),
        }
        ev_addrs.push(addr);
    }
    w.buf
}

fn write_dg(w: &mut W, dg: &DataGroupSpec, version: u16) -> u64 {
    let ids = dg.rec_id_size as usize;
    let rec_id = |id: u64| id.to_le_bytes()[..ids].to_vec();

    // The data: records of all groups, interleaved round robin when there are several.
    let data_link = match &dg.layout {
        DataLayout::Column { per_block } => {
            let g = &dg.groups[0];
            let db = g.data_bytes as usize;
            let per = (*per_block).max(1);
            let mut dvs = Vec::new();
            let mut dis = Vec::new();
            for chunk in g.records.chunks(per) {
                let values: Vec<u8> = chunk.iter().flat_map(|r| r[..db].to_vec()).collect();
                dvs.push(w.data_block(b"DV", &values, None));
                if g.inval_bytes > 0 {
                    let inval: Vec<u8> = chunk.iter().flat_map(|r| r[db..].to_vec()).collect();
                    dis.push(w.data_block(b"DI", &inval, None));
                }
            }
            let mut links = vec![0u64];
            links.extend(&dvs);
            links.extend(&dis);
            let mut d = Vec::new();
            let flags: u32 = 1 | if dis.is_empty() { 0 } else { 1 << 31 };
            d.extend_from_slice(&flags.to_le_bytes());
            d.extend_from_slice(&(dvs.len() as u32).to_le_bytes());
            d.extend_from_slice(&(per as u64).to_le_bytes());
            w.block(b"##LD", &links, &d)
        }
        layout => {
            let mut bytes = Vec::new();
            let mut cursors = vec![0usize; dg.groups.len()];
            loop {
                let mut any = false;
                for (gi, g) in dg.groups.iter().enumerate() {
                    if let Some(r) = g.records.get(cursors[gi]) {
                        bytes.extend(rec_id(g.record_id));
                        if g.vlsd {
                            bytes.extend_from_slice(&(r.len() as u32).to_le_bytes());
                        }
                        bytes.extend_from_slice(r);
                        cursors[gi] += 1;
                        any = true;
                    }
                }
                if !any {
                    break;
                }
            }
            match layout {
                DataLayout::Single => w.data_block(b"DT", &bytes, None),
                &DataLayout::List { block_size, zip, per_list, header_list } => {
                    w.list(b"DT", &bytes, block_size, zip, per_list, header_list)
                }
                DataLayout::Column { .. } => unreachable!(),
            }
        }
    };

    // Channel groups first (without channels) so VLSD channels can refer to them.
    let mut cg_addrs = Vec::new();
    for g in &dg.groups {
        let name = w.tx(&g.name);
        let comment = w.md(&g.comment);
        let source = g.source.as_ref().map(|s| write_si(w, s)).unwrap_or(0);
        let mut d = Vec::new();
        d.extend_from_slice(&g.record_id.to_le_bytes());
        let cycles = g.cycles.unwrap_or(g.records.len() as u64);
        d.extend_from_slice(&cycles.to_le_bytes());
        d.extend_from_slice(&(if g.vlsd { 1u16 } else { 0 }).to_le_bytes());
        d.extend_from_slice(&0u16.to_le_bytes());
        d.extend_from_slice(&[0; 4]);
        if g.vlsd {
            let total: u64 = g.records.iter().map(|r| 4 + r.len() as u64).sum();
            d.extend_from_slice(&total.to_le_bytes());
        } else {
            d.extend_from_slice(&g.data_bytes.to_le_bytes());
            d.extend_from_slice(&g.inval_bytes.to_le_bytes());
        }
        let mut links = vec![0, 0, name, source, 0, comment];
        if version >= 420 {
            links.push(0);
        }
        cg_addrs.push(w.block(b"##CG", &links, &d));
    }
    for pair in cg_addrs.windows(2) {
        w.patch(pair[0], 0, pair[1]);
    }
    for (g, &cg) in dg.groups.iter().zip(&cg_addrs) {
        if g.vlsd {
            continue;
        }
        let mut addrs = Vec::new();
        let mut mlsd = Vec::new();
        let first = write_channels(w, &g.channels, &cg_addrs, &mut addrs, &mut mlsd);
        w.patch(cg, 1, first);
        for (cn, target) in mlsd {
            w.patch(cn, 5, addrs[target]);
        }
    }

    let d = vec![dg.rec_id_size, 0, 0, 0, 0, 0, 0, 0];
    w.block(b"##DG", &[0, cg_addrs.first().copied().unwrap_or(0), data_link, 0], &d)
}

/// Write a channel list; `addrs` collects the address of each top-level channel by index.
fn write_channels(
    w: &mut W,
    chans: &[ChannelSpec],
    cgs: &[u64],
    addrs: &mut Vec<u64>,
    mlsd: &mut Vec<(u64, usize)>,
) -> u64 {
    let mut first = 0;
    let mut prev: Option<u64> = None;
    for ch in chans {
        let name = w.tx(&ch.name);
        let unit = if ch.unit.is_empty() { 0 } else { w.tx(&ch.unit) };
        let comment = w.md(&if ch.comment.is_empty() {
            String::new()
        } else {
            format!("<CNcomment><TX>{}</TX></CNcomment>", ch.comment)
        });
        let cc = ch.conversion.as_ref().map(|c| write_cc(w, c, None)).unwrap_or(0);
        let source = ch.source.as_ref().map(|s| write_si(w, s)).unwrap_or(0);
        let data = match &ch.signal {
            Signal::Record | Signal::MaxLength(_) => 0,
            Signal::SignalData { values, block_size, zip } => {
                let mut bytes = Vec::new();
                for v in values {
                    bytes.extend_from_slice(&(v.len() as u32).to_le_bytes());
                    bytes.extend_from_slice(v);
                }
                let z = zip.then_some(Zip::Deflate);
                if *block_size == 0 {
                    w.data_block(b"SD", &bytes, z)
                } else {
                    w.list(b"SD", &bytes, *block_size, z, 0, false)
                }
            }
            Signal::VlsdGroup(i) => cgs[*i],
        };
        let mut d = vec![ch.kind, ch.sync, ch.data_type, ch.bit_offset];
        d.extend_from_slice(&ch.byte_offset.to_le_bytes());
        d.extend_from_slice(&ch.bit_count.to_le_bytes());
        d.extend_from_slice(&ch.flags.to_le_bytes());
        d.extend_from_slice(&ch.inval_bit.to_le_bytes());
        d.extend_from_slice(&[0, 0, 0, 0]);
        d.extend_from_slice(&[0; 48]);
        let addr = w.block(b"##CN", &[0, 0, name, source, cc, data, unit, comment], &d);
        addrs.push(addr);
        if let Signal::MaxLength(t) = ch.signal {
            mlsd.push((addr, t));
        }
        if let Some(a) = &ch.array {
            let mut d = vec![0u8, 0];
            d.extend_from_slice(&(a.dims.len() as u16).to_le_bytes());
            let flags: u32 = if a.inverse { 1 << 6 } else { 0 };
            d.extend_from_slice(&flags.to_le_bytes());
            d.extend_from_slice(&a.byte_offset_base.to_le_bytes());
            d.extend_from_slice(&a.inval_bit_base.to_le_bytes());
            for dim in &a.dims {
                d.extend_from_slice(&dim.to_le_bytes());
            }
            let ca = w.block(b"##CA", &[0], &d);
            w.patch(addr, 1, ca);
        } else if !ch.members.is_empty() {
            let mut inner = Vec::new();
            let m = write_channels(w, &ch.members, cgs, &mut inner, &mut Vec::new());
            w.patch(addr, 1, m);
        }
        match prev {
            Some(p) => w.patch(p, 0, addr),
            None => first = addr,
        }
        prev = Some(addr);
    }
    first
}

fn write_si(w: &mut W, s: &SourceSpec) -> u64 {
    let name = w.tx(&s.name);
    let path = w.tx(&s.path);
    w.block(b"##SI", &[name, path, 0], &[s.kind, s.bus, 0, 0, 0, 0, 0, 0])
}

fn write_cc(w: &mut W, cc: &Cc, name: Option<&str>) -> u64 {
    let mut unit = String::new();
    let mut cc = cc;
    while let Cc::WithUnit(u, inner) = cc {
        unit = u.clone();
        cc = inner;
    }
    let mut refs: Vec<u64> = Vec::new();
    let mut vals: Vec<u64> = Vec::new();
    let f = |v: f64| v.to_bits();
    let target = |w: &mut W, t: &CcRef| match t {
        // An empty text still gets a block: a nil link would mean "keep the raw value".
        CcRef::Text(s) if s.is_empty() => w.block(b"##TX", &[], &[0]),
        CcRef::Text(s) => w.tx(s),
        CcRef::Conv(c) => write_cc(w, c, None),
        CcRef::Nil => 0,
    };
    let kind = match cc {
        Cc::Linear { a, b } => {
            vals = vec![f(*b), f(*a)];
            1
        }
        Cc::Rational(p) => {
            vals = p.iter().map(|&v| f(v)).collect();
            2
        }
        Cc::Formula(s) => {
            refs.push(w.tx(s));
            3
        }
        Cc::TableInterp(t) | Cc::Table(t) => {
            vals = t.iter().flat_map(|&(k, v)| [f(k), f(v)]).collect();
            if matches!(cc, Cc::TableInterp(_)) {
                4
            } else {
                5
            }
        }
        Cc::RangeToValue(r, default) => {
            vals = r.iter().flat_map(|&(lo, hi, v)| [f(lo), f(hi), f(v)]).collect();
            vals.push(f(*default));
            6
        }
        Cc::ValueToText(entries, default) => {
            for (k, t) in entries {
                vals.push(f(*k));
                refs.push(target(w, t));
            }
            refs.push(target(w, default));
            7
        }
        Cc::RangeToText(entries, default) => {
            for (lo, hi, t) in entries {
                vals.push(f(*lo));
                vals.push(f(*hi));
                refs.push(target(w, t));
            }
            refs.push(target(w, default));
            8
        }
        Cc::TextToValue(entries, default) => {
            for (k, v) in entries {
                refs.push(w.tx(k));
                vals.push(f(*v));
            }
            vals.push(f(*default));
            9
        }
        Cc::TextToText(entries, default) => {
            for (k, v) in entries {
                refs.push(w.tx(k));
                refs.push(v.as_ref().map(|v| w.tx(v)).unwrap_or(0));
            }
            refs.push(default.as_ref().map(|v| w.tx(v)).unwrap_or(0));
            10
        }
        Cc::Bitfield(parts) => {
            for (mask, pname, c) in parts {
                vals.push(*mask);
                refs.push(write_cc(w, c, pname.as_deref()));
            }
            11
        }
        Cc::WithUnit(..) => unreachable!("unwrapped above"),
    };
    let name = name.map(|n| w.tx(n)).unwrap_or(0);
    let unit = w.tx(&unit);
    let mut d = vec![kind, 0];
    d.extend_from_slice(&0u16.to_le_bytes());
    d.extend_from_slice(&(refs.len() as u16).to_le_bytes());
    d.extend_from_slice(&(vals.len() as u16).to_le_bytes());
    d.extend_from_slice(&[0; 16]);
    for v in &vals {
        d.extend_from_slice(&v.to_le_bytes());
    }
    let mut links = vec![name, unit, 0, 0];
    links.extend(&refs);
    w.block(b"##CC", &links, &d)
}

/// MDF 3 files.
pub mod v3 {
    /// A conversion as MDF 3 stores it.
    #[derive(Clone, Debug, PartialEq)]
    pub enum Cc3 {
        Linear {
            a: f64,
            b: f64,
        },
        TableInterp(Vec<(f64, f64)>),
        Table(Vec<(f64, f64)>),
        Polynomial([f64; 6]),
        Exponential([f64; 7]),
        Logarithmic([f64; 7]),
        Rational([f64; 6]),
        Formula(String),
        ValueToText(Vec<(f64, String)>),
        /// Ranges with texts; the first text is the default.
        RangeToText(String, Vec<(f64, f64, String)>),
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Channel3 {
        pub name: String,
        /// Longer than 31 characters: stored in a TX block as the long name.
        pub long_name: bool,
        pub display_name: Option<String>,
        pub master: bool,
        pub data_type: u16,
        /// Bit position in the record, after the record ID.
        pub start_bit: u32,
        pub bit_count: u16,
        pub unit: String,
        pub conversion: Option<Cc3>,
        /// Vector CAN source: (CAN id, channel, message, sender).
        pub can_source: Option<(u32, u32, String, String)>,
    }

    impl Channel3 {
        pub fn new(name: &str, data_type: u16, start_bit: u32, bit_count: u16) -> Channel3 {
            Channel3 {
                name: name.into(),
                long_name: false,
                display_name: None,
                master: false,
                data_type,
                start_bit,
                bit_count,
                unit: String::new(),
                conversion: None,
                can_source: None,
            }
        }
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Group3 {
        pub record_id: u8,
        pub record_size: u16,
        pub channels: Vec<Channel3>,
        pub records: Vec<Vec<u8>>,
        pub comment: String,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct DataGroup3 {
        /// 0, 1 (before each record) or 2 (before and after).
        pub record_ids: u16,
        pub groups: Vec<Group3>,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct File3 {
        /// 300, 310, 320, 330.
        pub version: u16,
        pub big_endian: bool,
        pub code_page: u16,
        pub date: String,
        pub time: String,
        pub author: String,
        /// For 3.20+: (nanoseconds since 1970 in local time, UTC offset in hours).
        pub timestamp: Option<(u64, i16)>,
        pub data_groups: Vec<DataGroup3>,
    }

    impl Default for File3 {
        fn default() -> File3 {
            File3 {
                version: 330,
                big_endian: false,
                code_page: 0,
                date: "14:11:2023".into(),
                time: "22:13:20".into(),
                author: "tester".into(),
                timestamp: None,
                data_groups: Vec::new(),
            }
        }
    }

    struct W3 {
        buf: Vec<u8>,
    }

    impl W3 {
        fn block(&mut self, id: &[u8; 2], body: &[u8]) -> u32 {
            let addr = self.buf.len() as u32;
            self.buf.extend_from_slice(id);
            self.buf.extend_from_slice(&((body.len() + 4) as u16).to_le_bytes());
            self.buf.extend_from_slice(body);
            addr
        }

        fn tx(&mut self, s: &str) -> u32 {
            if s.is_empty() {
                return 0;
            }
            let mut b = s.as_bytes().to_vec();
            b.push(0);
            self.block(b"TX", &b)
        }

        fn patch(&mut self, at: u32, value: u32) {
            self.buf[at as usize..at as usize + 4].copy_from_slice(&value.to_le_bytes());
        }
    }

    fn fixed(s: &str, n: usize) -> Vec<u8> {
        let mut b = s.as_bytes().to_vec();
        b.resize(n, 0);
        b
    }

    fn cc(w: &mut W3, c: &Cc3, unit: &str) -> u32 {
        let mut body = Vec::new();
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&0f64.to_le_bytes());
        body.extend_from_slice(&0f64.to_le_bytes());
        body.extend_from_slice(&fixed(unit, 20));
        let mut params = Vec::new();
        let (kind, n): (u16, usize) = match c {
            Cc3::Linear { a, b } => {
                params.extend(b.to_le_bytes());
                params.extend(a.to_le_bytes());
                (0, 2)
            }
            Cc3::TableInterp(t) | Cc3::Table(t) => {
                for (k, v) in t {
                    params.extend(k.to_le_bytes());
                    params.extend(v.to_le_bytes());
                }
                (if matches!(c, Cc3::TableInterp(_)) { 1 } else { 2 }, t.len())
            }
            Cc3::Polynomial(p) | Cc3::Rational(p) => {
                p.iter().for_each(|v| params.extend(v.to_le_bytes()));
                (if matches!(c, Cc3::Polynomial(_)) { 6 } else { 9 }, 6)
            }
            Cc3::Exponential(p) | Cc3::Logarithmic(p) => {
                p.iter().for_each(|v| params.extend(v.to_le_bytes()));
                (if matches!(c, Cc3::Exponential(_)) { 7 } else { 8 }, 7)
            }
            Cc3::Formula(f) => {
                params.extend(fixed(f, 256));
                (10, 0)
            }
            Cc3::ValueToText(entries) => {
                for (v, t) in entries {
                    params.extend(v.to_le_bytes());
                    params.extend(fixed(t, 32));
                }
                (11, entries.len())
            }
            Cc3::RangeToText(default, entries) => {
                let d = w.tx(default);
                params.extend(0f64.to_le_bytes());
                params.extend(0f64.to_le_bytes());
                params.extend(d.to_le_bytes());
                for (lo, hi, t) in entries {
                    let tx = w.tx(t);
                    params.extend(lo.to_le_bytes());
                    params.extend(hi.to_le_bytes());
                    params.extend(tx.to_le_bytes());
                }
                (12, entries.len() + 1)
            }
        };
        body.extend_from_slice(&kind.to_le_bytes());
        body.extend_from_slice(&(n as u16).to_le_bytes());
        body.extend_from_slice(&params);
        w.block(b"CC", &body)
    }

    /// Serialise an MDF 3 file.
    pub fn write(spec: &File3) -> Vec<u8> {
        let mut w = W3 { buf: Vec::new() };
        let mut id = Vec::new();
        id.extend_from_slice(b"MDF     ");
        id.extend_from_slice(
            format!("{}.{:02}    ", spec.version / 100, spec.version % 100).as_bytes(),
        );
        id.extend_from_slice(b"mdf-rs  ");
        id.extend_from_slice(&(spec.big_endian as u16).to_le_bytes());
        id.extend_from_slice(&0u16.to_le_bytes());
        id.extend_from_slice(&spec.version.to_le_bytes());
        id.extend_from_slice(&spec.code_page.to_le_bytes());
        id.resize(64, 0);
        w.buf = id;

        let mut hd = Vec::new();
        hd.extend_from_slice(&[0; 12]);
        hd.extend_from_slice(&(spec.data_groups.len() as u16).to_le_bytes());
        hd.extend_from_slice(&fixed(&spec.date, 10));
        hd.extend_from_slice(&fixed(&spec.time, 8));
        hd.extend_from_slice(&fixed(&spec.author, 32));
        hd.extend_from_slice(&fixed("", 96));
        if let Some((ts, off)) = spec.timestamp {
            hd.extend_from_slice(&ts.to_le_bytes());
            hd.extend_from_slice(&off.to_le_bytes());
            hd.extend_from_slice(&0u16.to_le_bytes());
            hd.extend_from_slice(&fixed("local PC", 32));
        }
        let hd_addr = w.block(b"HD", &hd);
        let mut prev_dg_link = hd_addr + 4;
        for dg in &spec.data_groups {
            let ids = dg.record_ids.min(2) as usize;
            // Data: records interleaved round robin.
            let mut data = Vec::new();
            let mut cur = vec![0usize; dg.groups.len()];
            loop {
                let mut any = false;
                for (gi, g) in dg.groups.iter().enumerate() {
                    if let Some(r) = g.records.get(cur[gi]) {
                        if ids >= 1 {
                            data.push(g.record_id);
                        }
                        data.extend_from_slice(r);
                        if ids == 2 {
                            data.push(g.record_id);
                        }
                        cur[gi] += 1;
                        any = true;
                    }
                }
                if !any {
                    break;
                }
            }
            let data_addr = w.buf.len() as u32;
            w.buf.extend_from_slice(&data);
            let mut dg_body = Vec::new();
            dg_body.extend_from_slice(&[0; 16]);
            dg_body.extend_from_slice(&(dg.groups.len() as u16).to_le_bytes());
            dg_body.extend_from_slice(&dg.record_ids.to_le_bytes());
            dg_body.extend_from_slice(&[0; 4]);
            let dg_addr = w.block(b"DG", &dg_body);
            w.patch(dg_addr + 4 + 12, data_addr);
            w.patch(prev_dg_link, dg_addr);
            prev_dg_link = dg_addr + 4;
            let mut prev_cg_link = dg_addr + 8;
            for g in &dg.groups {
                let comment = w.tx(&g.comment);
                let mut cg_body = Vec::new();
                cg_body.extend_from_slice(&[0; 8]);
                cg_body.extend_from_slice(&comment.to_le_bytes());
                cg_body.extend_from_slice(&(g.record_id as u16).to_le_bytes());
                cg_body.extend_from_slice(&(g.channels.len() as u16).to_le_bytes());
                cg_body.extend_from_slice(&g.record_size.to_le_bytes());
                cg_body.extend_from_slice(&(g.records.len() as u32).to_le_bytes());
                let cg_addr = w.block(b"CG", &cg_body);
                w.patch(prev_cg_link, cg_addr);
                prev_cg_link = cg_addr + 4;
                let mut prev_cn_link = cg_addr + 8;
                for ch in &g.channels {
                    let conv =
                        ch.conversion.as_ref().map(|c| cc(&mut w, c, &ch.unit)).unwrap_or_else(
                            || {
                                if ch.unit.is_empty() {
                                    0
                                } else {
                                    cc(&mut w, &Cc3::Linear { a: 1.0, b: 0.0 }, &ch.unit)
                                }
                            },
                        );
                    let ce = match &ch.can_source {
                        Some((id, chan, msg, sender)) => {
                            let mut b = Vec::new();
                            b.extend_from_slice(&19u16.to_le_bytes());
                            b.extend_from_slice(&id.to_le_bytes());
                            b.extend_from_slice(&chan.to_le_bytes());
                            b.extend_from_slice(&fixed(msg, 36));
                            b.extend_from_slice(&fixed(sender, 36));
                            w.block(b"CE", &b)
                        }
                        None => 0,
                    };
                    let long = if ch.long_name { w.tx(&ch.name) } else { 0 };
                    let display = ch.display_name.as_deref().map(|d| w.tx(d)).unwrap_or(0);
                    let mut b = Vec::new();
                    b.extend_from_slice(&0u32.to_le_bytes());
                    b.extend_from_slice(&conv.to_le_bytes());
                    b.extend_from_slice(&ce.to_le_bytes());
                    b.extend_from_slice(&0u32.to_le_bytes());
                    b.extend_from_slice(&0u32.to_le_bytes());
                    b.extend_from_slice(&(ch.master as u16).to_le_bytes());
                    b.extend_from_slice(&fixed(if ch.long_name { "" } else { &ch.name }, 32));
                    b.extend_from_slice(&fixed("", 128));
                    b.extend_from_slice(&((ch.start_bit % 65536) as u16).to_le_bytes());
                    b.extend_from_slice(&ch.bit_count.to_le_bytes());
                    b.extend_from_slice(&ch.data_type.to_le_bytes());
                    b.extend_from_slice(&0u16.to_le_bytes());
                    b.extend_from_slice(&[0; 24]);
                    b.extend_from_slice(&long.to_le_bytes());
                    b.extend_from_slice(&display.to_le_bytes());
                    b.extend_from_slice(&((ch.start_bit / 65536 * 8192) as u16).to_le_bytes());
                    let cn = w.block(b"CN", &b);
                    w.patch(prev_cn_link, cn);
                    prev_cn_link = cn + 4;
                }
            }
        }
        w.buf
    }
}
