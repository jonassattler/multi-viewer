//! The bytes of a data group as one logical stream, whatever blocks hold them.
//!
//! MDF 4 data can sit in one DT block, in a DL list of DT or DZ (compressed) blocks, behind an
//! HL header, or (4.2) in LD lists of DV value and DI invalidation blocks. Records may straddle
//! block boundaries. A [`Stream`] maps logical positions to fragments; [`Reader`] serves byte
//! ranges from it, decompressing (with a bounded cache) as needed.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::ops::Deref;
use std::sync::{Arc, Mutex};

use crate::bytes::{le_uint, slice, Cursor, FileBytes};
use crate::{Error, Result};

/// The file plus a cache of decompressed blocks.
pub(crate) struct Source {
    pub file: FileBytes,
    cache: Mutex<ZCache>,
}

impl Source {
    pub fn new(file: FileBytes) -> Source {
        Source { file, cache: Mutex::new(ZCache::default()) }
    }
}

/// Decompressed DZ blocks, evicted oldest first beyond a byte budget.
#[derive(Default)]
struct ZCache {
    map: HashMap<u64, Arc<Vec<u8>>>,
    order: VecDeque<u64>,
    bytes: usize,
}

const ZCACHE_BUDGET: usize = 256 << 20;

/// Decompressed sizes beyond this are refused (a corrupt or hostile header).
const MAX_INFLATED: u64 = 4 << 30;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FragKind {
    Raw { offset: u64 },
    Zipped { offset: u64, zlen: u64, zip: u8, param: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fragment {
    /// Logical position of the fragment's first byte.
    pub start: u64,
    pub len: u64,
    pub kind: FragKind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Stream {
    pub frags: Vec<Fragment>,
    pub len: u64,
}

impl Stream {
    pub fn push(&mut self, len: u64, kind: FragKind) {
        if len > 0 {
            self.frags.push(Fragment { start: self.len, len, kind });
            self.len += len;
        }
    }

    pub fn raw(offset: u64, len: u64) -> Stream {
        let mut s = Stream::default();
        s.push(len, FragKind::Raw { offset });
        s
    }

    fn find(&self, pos: u64) -> usize {
        self.frags.partition_point(|f| f.start + f.len <= pos)
    }

    fn fragment<'a>(&self, src: &'a Source, i: usize) -> Result<Chunk<'a>> {
        let f = &self.frags[i];
        match f.kind {
            FragKind::Raw { offset } => {
                Ok(Chunk::Borrowed(slice(&src.file, offset, f.len, "data block")?))
            }
            FragKind::Zipped { offset, zlen, zip, param } => {
                if let Some(hit) = src.cache.lock().map_err(|_| poisoned())?.map.get(&offset) {
                    return Ok(Chunk::Shared(hit.clone()));
                }
                let zipped = slice(&src.file, offset, zlen, "compressed data block")?;
                let data = Arc::new(inflate(zipped, zip, param, f.len)?);
                let mut cache = src.cache.lock().map_err(|_| poisoned())?;
                // Another thread may have been unpacking the same block meanwhile: counted twice,
                // its bytes would never be given back.
                if data.len() <= ZCACHE_BUDGET / 4 && !cache.map.contains_key(&offset) {
                    cache.bytes += data.len();
                    cache.map.insert(offset, data.clone());
                    cache.order.push_back(offset);
                    while cache.bytes > ZCACHE_BUDGET {
                        let Some(old) = cache.order.pop_front() else { break };
                        if let Some(v) = cache.map.remove(&old) {
                            cache.bytes -= v.len();
                        }
                    }
                }
                Ok(Chunk::Shared(data))
            }
        }
    }
}

fn poisoned() -> Error {
    Error::Format("a reader thread panicked while holding the block cache".into())
}

pub(crate) enum Chunk<'a> {
    Borrowed(&'a [u8]),
    Shared(Arc<Vec<u8>>),
}

impl Deref for Chunk<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Chunk::Borrowed(b) => b,
            Chunk::Shared(v) => v,
        }
    }
}

/// Decompress one DZ payload to exactly `org_len` bytes.
///
/// Zip types: 0 deflate, 1 transposed deflate (MDF 4.1); 2/3 Zstandard and 4/5 LZ4 frames, plain
/// and transposed, as written by asammdf.
pub(crate) fn inflate(zipped: &[u8], zip: u8, param: u32, org_len: u64) -> Result<Vec<u8>> {
    if org_len > MAX_INFLATED {
        return Err(Error::Format(format!("compressed block claims {org_len} bytes")));
    }
    let mut out = Vec::with_capacity(org_len.min(64 << 20) as usize);
    let limit = org_len + 1;
    let res = match zip {
        0 | 1 => flate2::read::ZlibDecoder::new(zipped).take(limit).read_to_end(&mut out),
        2 | 3 => match ruzstd::decoding::StreamingDecoder::new(zipped) {
            Ok(d) => d.take(limit).read_to_end(&mut out),
            Err(e) => return Err(Error::Format(format!("Zstandard block: {e}"))),
        },
        4 | 5 => lz4_flex::frame::FrameDecoder::new(zipped).take(limit).read_to_end(&mut out),
        _ => return Err(Error::Unsupported(format!("compression type {zip}"))),
    };
    res.map_err(|e| Error::Format(format!("compressed block does not inflate: {e}")))?;
    if out.len() as u64 != org_len {
        return Err(Error::Format(format!(
            "compressed block inflates to {} bytes, header says {org_len}",
            out.len()
        )));
    }
    if zip % 2 == 1 && param > 1 && param as usize <= out.len() {
        out = untranspose(&out, param as usize);
    }
    Ok(out)
}

/// Undo the column transposition: the leading `lines × cols` bytes were stored column by column.
pub(crate) fn untranspose(data: &[u8], cols: usize) -> Vec<u8> {
    let lines = data.len() / cols;
    let body = lines * cols;
    let mut out = vec![0u8; data.len()];
    for c in 0..cols {
        let column = &data[c * lines..(c + 1) * lines];
        for (l, &b) in column.iter().enumerate() {
            out[l * cols + c] = b;
        }
    }
    out[body..].copy_from_slice(&data[body..]);
    out
}

/// Serves byte ranges of a stream, keeping the current fragment at hand.
pub(crate) struct Reader<'a> {
    stream: &'a Stream,
    src: &'a Source,
    frag: usize,
    chunk: Option<Chunk<'a>>,
    buf: Vec<u8>,
}

impl<'a> Reader<'a> {
    pub fn new(stream: &'a Stream, src: &'a Source) -> Reader<'a> {
        Reader { stream, src, frag: usize::MAX, chunk: None, buf: Vec::new() }
    }

    fn load(&mut self, i: usize) -> Result<()> {
        if self.frag != i || self.chunk.is_none() {
            self.chunk = Some(self.stream.fragment(self.src, i)?);
            self.frag = i;
        }
        Ok(())
    }

    /// Bytes `pos .. pos + n` of the stream.
    pub fn get(&mut self, pos: u64, n: usize) -> Result<&[u8]> {
        if n == 0 {
            return Ok(&[]);
        }
        let end = pos.checked_add(n as u64).filter(|&e| e <= self.stream.len).ok_or_else(|| {
            Error::Format(format!(
                "read of {n} bytes at {pos} beyond the data ({} bytes)",
                self.stream.len
            ))
        })?;
        let current = self.stream.frags.get(self.frag);
        let i = match current {
            Some(f) if f.start <= pos && pos < f.start + f.len => self.frag,
            _ => self.stream.find(pos),
        };
        self.load(i)?;
        let f = &self.stream.frags[i];
        let off = (pos - f.start) as usize;
        if end <= f.start + f.len {
            let chunk = self.chunk.as_ref().expect("loaded");
            return chunk
                .get(off..off + n)
                .ok_or_else(|| Error::Format("data block shorter than stated".into()));
        }
        // The range straddles fragments: gather it.
        let mut buf = std::mem::take(&mut self.buf);
        buf.clear();
        let mut at = pos;
        let mut i = i;
        while (buf.len()) < n {
            if i >= self.stream.frags.len() {
                return Err(Error::Format("data block shorter than stated".into()));
            }
            self.load(i)?;
            let f = &self.stream.frags[i];
            let chunk = self.chunk.as_ref().expect("loaded");
            let off = (at - f.start) as usize;
            let take = (n - buf.len()).min(chunk.len().saturating_sub(off));
            if take == 0 {
                return Err(Error::Format("data block shorter than stated".into()));
            }
            buf.extend_from_slice(&chunk[off..off + take]);
            at += take as u64;
            i += 1;
        }
        self.buf = buf;
        Ok(&self.buf)
    }
}

/// A data group's value stream and, for MDF 4.2 column storage, its invalidation stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct Streams {
    pub data: Stream,
    pub inval: Option<Stream>,
    /// LD column storage: records are `data_bytes` long and invalidation bytes live apart.
    pub column: bool,
}

/// Collect the fragments behind an MDF 4 data link.
pub(crate) fn v4_streams(
    file: &[u8],
    addr: u64,
    tail_to_eof: bool,
    warnings: &mut Vec<String>,
) -> Result<Streams> {
    let mut b = Builder { file, seen: HashSet::new(), warnings, tail_to_eof };
    let mut s = Streams::default();
    if addr == 0 {
        return Ok(s);
    }
    let id = block_id(file, addr)?;
    if &id == b"##LD" {
        s.column = true;
        let mut inval = Stream::default();
        let mut next = addr;
        while next != 0 {
            if !b.seen.insert(next) {
                b.warnings.push(format!("LD list loops back to {next:#x}"));
                break;
            }
            let (links, data) = block_parts(file, next, b"##LD")?;
            let mut c = Cursor::new(data, "LD block");
            let _flags = c.u32()?;
            let count = c.u32()? as usize;
            let rest = &links[1..];
            let (values, invals) = if rest.len() >= 2 * count {
                (&rest[..count], Some(&rest[count..2 * count]))
            } else {
                (&rest[..count.min(rest.len())], None)
            };
            for &v in values {
                b.add(v, &mut s.data, 0)?;
            }
            if let Some(invals) = invals {
                for &v in invals {
                    b.add(v, &mut inval, 0)?;
                }
            }
            next = links[0];
        }
        if !inval.frags.is_empty() {
            s.inval = Some(inval);
        }
    } else {
        b.add(addr, &mut s.data, 0)?;
    }
    Ok(s)
}

struct Builder<'a, 'w> {
    file: &'a [u8],
    seen: HashSet<u64>,
    warnings: &'w mut Vec<String>,
    tail_to_eof: bool,
}

impl Builder<'_, '_> {
    fn add(&mut self, addr: u64, out: &mut Stream, depth: u32) -> Result<()> {
        if addr == 0 {
            return Ok(());
        }
        if depth > 8 {
            return Err(Error::Format("data lists nest too deeply".into()));
        }
        if !self.seen.insert(addr) {
            self.warnings
                .push(format!("data block {addr:#x} is referenced twice; ignored the second time"));
            return Ok(());
        }
        let id = block_id(self.file, addr)?;
        match &id {
            b"##DT" | b"##SD" | b"##RD" | b"##DV" | b"##DI" | b"##RV" | b"##RI" => {
                let len = block_len(self.file, addr)?;
                let avail = (self.file.len() as u64).saturating_sub(addr + 24);
                let mut data_len = len.saturating_sub(24);
                if data_len > avail {
                    self.warnings.push(format!(
                        "{} block at {addr:#x} is cut short by the end of the file",
                        String::from_utf8_lossy(&id[2..])
                    ));
                    data_len = avail;
                } else if self.tail_to_eof
                    && addr + 24 + data_len < self.file.len() as u64
                    && is_last_block(self.file, addr, len)
                {
                    // Unfinalised: the last DT's length was never updated; its data runs to the end.
                    data_len = avail;
                }
                out.push(data_len, FragKind::Raw { offset: addr + 24 });
            }
            b"##DZ" => {
                let (_, data) = block_parts(self.file, addr, b"##DZ")?;
                let mut c = Cursor::new(data, "DZ block");
                let _org_type = c.take(2)?;
                let zip = c.u8()?;
                c.skip(1)?;
                let param = c.u32()?;
                let org_len = c.u64()?;
                let zlen = c.u64()?;
                let offset = addr + 24 + c.pos() as u64;
                slice(self.file, offset, zlen, "DZ block data")?;
                if org_len > MAX_INFLATED || out.len.checked_add(org_len).is_none() {
                    return Err(Error::Format(format!(
                        "DZ block at {addr:#x} claims {org_len} bytes"
                    )));
                }
                out.push(org_len, FragKind::Zipped { offset, zlen, zip, param });
            }
            b"##DL" => {
                let mut next = addr;
                let mut first = true;
                while next != 0 {
                    if !first && !self.seen.insert(next) {
                        self.warnings.push(format!("DL list loops back to {next:#x}"));
                        break;
                    }
                    first = false;
                    let (links, data) = block_parts(self.file, next, b"##DL")?;
                    let mut c = Cursor::new(data, "DL block");
                    let _flags = c.u8()?;
                    c.skip(3)?;
                    let count = c.u32()? as usize;
                    let items: Vec<u64> = links.iter().skip(1).take(count).copied().collect();
                    for item in items {
                        self.add(item, out, depth + 1)?;
                    }
                    next = links.first().copied().unwrap_or(0);
                }
            }
            b"##HL" => {
                let (links, _) = block_parts(self.file, addr, b"##HL")?;
                self.add(links.first().copied().unwrap_or(0), out, depth + 1)?;
            }
            _ => {
                return Err(Error::Format(format!(
                    "unexpected {} block at {addr:#x} where data was expected",
                    String::from_utf8_lossy(&id)
                )))
            }
        }
        Ok(())
    }
}

/// No other block starts after this one.
fn is_last_block(file: &[u8], addr: u64, len: u64) -> bool {
    let after = (addr + len.max(24)) as usize;
    // Blocks are 8-byte aligned; look for any block header ("##") at an aligned position.
    let mut p = after.div_ceil(8) * 8;
    while p + 4 <= file.len() {
        if &file[p..p + 2] == b"##"
            && file[p + 2].is_ascii_uppercase()
            && file[p + 3].is_ascii_uppercase()
        {
            return false;
        }
        p += 8;
    }
    true
}

pub(crate) fn block_id(file: &[u8], addr: u64) -> Result<[u8; 4]> {
    let b = slice(file, addr, 4, "block")?;
    Ok([b[0], b[1], b[2], b[3]])
}

pub(crate) fn block_len(file: &[u8], addr: u64) -> Result<u64> {
    Ok(le_uint(slice(file, addr + 8, 8, "block header")?))
}

/// The links and data section of the MDF 4 block at `addr`, which must be an `expect` block.
pub(crate) fn block_parts<'a>(
    file: &'a [u8],
    addr: u64,
    expect: &[u8; 4],
) -> Result<(Vec<u64>, &'a [u8])> {
    let head = slice(file, addr, 24, "block header")?;
    if &head[..4] != expect {
        return Err(Error::Format(format!(
            "expected a {} block at {addr:#x}, found {:?}",
            String::from_utf8_lossy(&expect[2..]),
            String::from_utf8_lossy(&head[..4])
        )));
    }
    let len = le_uint(&head[8..16]);
    let nlinks = le_uint(&head[16..24]);
    if len < 24 || nlinks > (len - 24) / 8 {
        return Err(Error::Format(format!(
            "{} block at {addr:#x} has length {len} and {nlinks} links",
            String::from_utf8_lossy(&expect[2..])
        )));
    }
    let body = slice(file, addr + 24, len - 24, "block")?;
    let (link_bytes, data) = body.split_at(nlinks as usize * 8);
    let links = link_bytes.as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect();
    Ok((links, data))
}

/// Where each channel group's records are in an unsorted data group.
#[derive(Debug, Default)]
pub(crate) struct DgIndex {
    /// Record ID → positions of each record's payload (after the ID).
    pub records: HashMap<u64, Vec<u64>>,
    pub vlsd: HashMap<u64, VlsdRecords>,
}

/// The records of a VLSD channel group: each is a 4-byte length and that many bytes.
#[derive(Debug, Default)]
pub(crate) struct VlsdRecords {
    /// Position of each value's bytes in the data stream.
    pub positions: Vec<u64>,
    pub lens: Vec<u32>,
    /// The offset by which fixed records refer to each value: positions in the concatenation
    /// of all (length, bytes) pairs of this group.
    pub offsets: Vec<u64>,
}

impl VlsdRecords {
    pub fn find(&self, offset: u64) -> Option<(u64, u32)> {
        let i = self.offsets.binary_search(&offset).ok()?;
        Some((self.positions[i], self.lens[i]))
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum RecordSize {
    Fixed(u64),
    Vlsd,
}

/// One pass over an unsorted data group, sorting records by their IDs.
pub(crate) fn index_unsorted(
    stream: &Stream,
    src: &Source,
    id_size: u8,
    id_after: bool,
    sizes: &HashMap<u64, RecordSize>,
) -> (DgIndex, Option<String>) {
    let mut idx = DgIndex::default();
    let mut vlsd_offsets: HashMap<u64, u64> = HashMap::new();
    let mut r = Reader::new(stream, src);
    let id_size = id_size as u64;
    let mut pos = 0u64;
    let warning = loop {
        if pos == stream.len {
            break None;
        }
        if pos + id_size > stream.len {
            break Some(format!(
                "{} stray bytes at the end of an unsorted data group",
                stream.len - pos
            ));
        }
        let id = match r.get(pos, id_size as usize) {
            Ok(b) => le_uint(b),
            Err(e) => break Some(e.to_string()),
        };
        let payload = pos + id_size;
        match sizes.get(&id) {
            Some(RecordSize::Fixed(n)) => {
                let end = payload + n + if id_after { id_size } else { 0 };
                if end > stream.len {
                    break Some(format!("the last record (ID {id}) is cut off"));
                }
                idx.records.entry(id).or_default().push(payload);
                pos = end;
            }
            Some(RecordSize::Vlsd) => {
                let len = match r.get(payload, 4) {
                    Ok(b) => le_uint(b),
                    Err(_) => break Some(format!("the last VLSD record (ID {id}) is cut off")),
                };
                let end = payload + 4 + len;
                if end > stream.len {
                    break Some(format!("the last VLSD record (ID {id}) is cut off"));
                }
                let v = idx.vlsd.entry(id).or_default();
                let off = vlsd_offsets.entry(id).or_insert(0);
                v.positions.push(payload + 4);
                v.lens.push(len as u32);
                v.offsets.push(*off);
                *off += 4 + len;
                pos = end;
            }
            None => break Some(format!("unknown record ID {id} at data position {pos}; the rest of the data group is skipped")),
        }
    };
    (idx, warning)
}

/// Read a value of the signal-data stream: 4-byte length, then the bytes.
pub(crate) fn read_sd_value<'r>(r: &'r mut Reader<'_>, offset: u64) -> Result<Cow<'r, [u8]>> {
    let len = le_uint(r.get(offset, 4)?);
    Ok(Cow::Borrowed(r.get(offset.saturating_add(4), len as usize)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untranspose_keeps_the_remainder() {
        // Three records of 4 bytes, stored by column, plus two trailing bytes.
        let records: Vec<u8> = (0u8..12).collect();
        let mut stored = Vec::new();
        for c in 0..4 {
            for l in 0..3 {
                stored.push(records[l * 4 + c]);
            }
        }
        stored.extend([100, 101]);
        let mut want = records.clone();
        want.extend([100, 101]);
        assert_eq!(untranspose(&stored, 4), want);
    }

    #[test]
    fn a_block_unpacked_by_many_threads_at_once_is_held_once() {
        use std::io::Write;
        let plain: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(&plain).unwrap();
        let zipped = z.finish().unwrap();
        let mut s = Stream::default();
        let zlen = zipped.len() as u64;
        s.push(plain.len() as u64, FragKind::Zipped { offset: 0, zlen, zip: 0, param: 0 });
        let src = Source::new(FileBytes::Owned(zipped));
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    assert_eq!(Reader::new(&s, &src).get(0, plain.len()).unwrap(), plain);
                });
            }
        });
        let cache = src.cache.lock().unwrap();
        assert_eq!((cache.map.len(), cache.order.len()), (1, 1));
        assert_eq!(cache.bytes, plain.len());
    }

    #[test]
    fn reader_spans_fragments() {
        let file: Vec<u8> = (0u8..100).collect();
        let src = Source::new(FileBytes::Owned(file));
        let mut s = Stream::default();
        s.push(10, FragKind::Raw { offset: 50 });
        s.push(5, FragKind::Raw { offset: 0 });
        s.push(10, FragKind::Raw { offset: 20 });
        let mut r = Reader::new(&s, &src);
        assert_eq!(r.get(8, 9).unwrap(), &[58, 59, 0, 1, 2, 3, 4, 20, 21]);
        assert_eq!(r.get(0, 2).unwrap(), &[50, 51]);
        assert_eq!(r.get(24, 1).unwrap(), &[29]);
        assert!(r.get(24, 2).is_err());
        assert_eq!(r.get(25, 0).unwrap(), &[] as &[u8]);
    }
}
