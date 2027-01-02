//! MTS RPC III time-history files (`.rsp`, `.tim`, `.drv`, `.rpc`, …).
//!
//! Follows the reference implementation `rpc3-file` (Andreas Martin, BSD-2-Clause) in what it
//! accepts and how it reads, and goes beyond it where that costs nothing: big-endian data,
//! lazy reads of any sample range straight from a memory map, and leniency where a viewer
//! should still show a file (a parameter count that disagrees with the records found is a
//! warning, not an error).
//!
//! # Layout
//!
//! A header of 512-byte blocks (see [`header`]), then the data in *groups*: each group holds
//! `PTS_PER_GROUP` consecutive samples of channel 1, then of channel 2, and so on. A channel
//! has `FRAMES * PTS_PER_FRAME` samples; the last group is padded to its full size, by the
//! reference writer with copies of the channel's last value. The true length is the
//! `SAMPLES` key when present, else (by default) the padding is stripped as the reference
//! does: the trailing run of values equal to the last one, shortest over all channels.
//!
//! `SHORT_INTEGER` samples are scaled by `SCALE.CHAN_n`; `FLOATING_POINT` (f32) are not.

pub mod header;
pub mod writer;

use std::fmt;
use std::ops::Range;
use std::path::Path;

use mapped::Mapped;

pub use header::Header;
pub use writer::{write, WriteChannel, WriteOptions};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("RPC III format error: {0}")]
    Format(String),
    #[error("unsupported RPC III file: {0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// How the samples are stored (`FORMAT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByteOrder {
    /// `BINARY` or `BINARY_IEEE_LITTLE_END`.
    Little,
    /// `BINARY_IEEE_BIG_END`.
    Big,
}

/// What a sample is (`DATA_TYPE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataType {
    /// 16-bit integers, scaled by the channel's `SCALE`. The default.
    ShortInteger,
    /// 32-bit IEEE floats, unscaled.
    FloatingPoint,
}

impl DataType {
    pub fn size(self) -> usize {
        match self {
            DataType::ShortInteger => 2,
            DataType::FloatingPoint => 4,
        }
    }
}

/// One channel as the header describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    /// 0-based position in the file; the header numbers channels from 1.
    pub index: usize,
    /// `DESC.CHAN_n`, or "Channel n" when missing.
    pub name: String,
    /// `UNITS.CHAN_n`, empty when missing.
    pub unit: String,
    /// `SCALE.CHAN_n`: physical value per integer step (1 for float data).
    pub scale: f64,
    pub lower_limit: Option<f64>,
    pub upper_limit: Option<f64>,
    /// `MAP.CHAN_n`: the physical channel this logical channel maps to.
    pub map: Option<i64>,
}

/// Where the samples are and how many there are.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub byte_order: ByteOrder,
    pub data_type: DataType,
    pub header_size: usize,
    pub channels: usize,
    pub pts_per_frame: usize,
    pub pts_per_group: usize,
    pub frames: usize,
    pub frames_per_group: usize,
    pub groups: usize,
    /// FRAMES * PTS_PER_FRAME: samples per channel before any padding is removed.
    pub stored_samples: usize,
    /// Samples per channel as read: SAMPLES, or stored samples less stripped padding.
    pub samples: usize,
    pub delta_t: f64,
}

impl Layout {
    /// Byte offset of sample `k` of channel `c`.
    pub fn offset(&self, c: usize, k: usize) -> usize {
        let g = k / self.pts_per_group;
        let within = k % self.pts_per_group;
        self.header_size
            + ((g * self.channels + c) * self.pts_per_group + within) * self.data_type.size()
    }

    /// Bytes the data needs: every group, full.
    pub fn data_size(&self) -> usize {
        self.groups * self.pts_per_group * self.channels * self.data_type.size()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ReadOptions {
    /// Remove the padding of the last group when the file has no `SAMPLES` key, as the
    /// reference reader does by default. This is a heuristic: a channel set that really
    /// ends on a constant run is shortened too.
    pub strip_padding: bool,
}

impl Default for ReadOptions {
    fn default() -> Self {
        ReadOptions { strip_padding: true }
    }
}

enum Storage {
    Map(Mapped),
    Bytes(Vec<u8>),
}

impl std::ops::Deref for Storage {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Storage::Map(m) => m,
            Storage::Bytes(b) => b,
        }
    }
}

/// An opened RPC III file. Opening reads the header (and, to strip padding, the last
/// group); samples are read on request.
pub struct Rpc3File {
    storage: Storage,
    pub header: Header,
    pub layout: Layout,
    pub channels: Vec<Channel>,
    /// Oddities that did not stop the file from opening.
    pub warnings: Vec<String>,
    /// How many padding samples were stripped (0 when SAMPLES was given or nothing was).
    pub stripped: usize,
}

impl fmt::Debug for Rpc3File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rpc3File")
            .field("layout", &self.layout)
            .field("channels", &self.channels.len())
            .finish()
    }
}

/// Integer samples, as stored, or floats.
#[derive(Clone, Debug, PartialEq)]
pub enum Raw {
    I16(Vec<i16>),
    F32(Vec<f32>),
}

impl Rpc3File {
    pub fn open(path: impl AsRef<Path>, options: ReadOptions) -> Result<Rpc3File> {
        let file = Rpc3File::from_storage(Storage::Map(Mapped::open(path)?), options)?;
        file.check()?;
        Ok(file)
    }

    /// Whether the file is still there as it was when it was opened: what was read of one that
    /// another program has made shorter since is not what was in it.
    pub fn check(&self) -> Result<()> {
        match &self.storage {
            Storage::Map(map) => Ok(map.check()?),
            Storage::Bytes(_) => Ok(()),
        }
    }

    pub fn from_bytes(bytes: Vec<u8>, options: ReadOptions) -> Result<Rpc3File> {
        Rpc3File::from_storage(Storage::Bytes(bytes), options)
    }

    /// Whether `bytes` (the start of a file) look like RPC III.
    pub fn sniff(bytes: &[u8]) -> bool {
        bytes.len() >= header::RECORD
            && bytes.starts_with(b"FORMAT")
            && bytes[6..header::KEY].iter().all(|&b| b == 0 || b == b' ')
    }

    fn from_storage(storage: Storage, options: ReadOptions) -> Result<Rpc3File> {
        let (header, header_size) = Header::parse(&storage)?;
        let mut warnings = Vec::new();

        let declared = header.integer("NUM_PARAMS").unwrap_or(0) as usize;
        if header.len() != declared {
            warnings.push(format!(
                "the header declares {declared} parameters but holds {} distinct ones",
                header.len()
            ));
        }

        let byte_order = match header.get("FORMAT").unwrap_or("") {
            "BINARY" | "BINARY_IEEE_LITTLE_END" => ByteOrder::Little,
            "BINARY_IEEE_BIG_END" => ByteOrder::Big,
            "ASCII" => return Err(Error::Unsupported("ASCII data (FORMAT=ASCII)".into())),
            other => return Err(Error::Unsupported(format!("FORMAT={other}"))),
        };

        match header.get("FILE_TYPE") {
            None | Some("TIME_HISTORY") | Some("CONFIGURATION") => {}
            Some(other) => {
                return Err(Error::Unsupported(format!(
                    "FILE_TYPE={other}; only TIME_HISTORY files hold time series"
                )))
            }
        }
        if let Some(tt) = header.get("TIME_TYPE") {
            let known = ["DRIVE", "RESPONSE", "MULT_DRIVE", "MULT_RESP", "1", "2", "3", "4"];
            if !known.contains(&tt) {
                warnings.push(format!("unusual TIME_TYPE={tt}"));
            }
        }

        let delta_t = header.require_number("DELTA_T")?;
        if !(delta_t.is_finite() && delta_t > 0.0) {
            return Err(Error::Format(format!("DELTA_T={delta_t} is not a valid sample interval")));
        }
        let channels = non_negative(&header, "CHANNELS")?;
        // A header without frames asks for no data, so the file's length would not object to a
        // count that is nonsense. Every channel has a parameter of its own at least.
        if channels > header::MAX_HEADER_BLOCKS * (header::BLOCK / header::RECORD) {
            return Err(Error::Format(format!(
                "CHANNELS={channels} is more than a header can describe"
            )));
        }
        let data_type = match header.get("DATA_TYPE").unwrap_or("SHORT_INTEGER") {
            "SHORT_INTEGER" => DataType::ShortInteger,
            "FLOATING_POINT" => DataType::FloatingPoint,
            other => return Err(Error::Unsupported(format!("DATA_TYPE={other}"))),
        };

        // A configuration file is a header without data.
        let configuration = header.get("FILE_TYPE") == Some("CONFIGURATION");
        let (frames, pts_per_frame, pts_per_group) = if configuration {
            (0, 1, 1)
        } else {
            (
                non_negative(&header, "FRAMES")?,
                non_negative(&header, "PTS_PER_FRAME")?,
                non_negative(&header, "PTS_PER_GROUP")?,
            )
        };
        if pts_per_frame == 0 || pts_per_group == 0 || !pts_per_group.is_multiple_of(pts_per_frame)
        {
            return Err(Error::Format(format!(
                "PTS_PER_GROUP={pts_per_group} must be a positive multiple of PTS_PER_FRAME={pts_per_frame}"
            )));
        }
        let frames_per_group = pts_per_group / pts_per_frame;
        if !frames.is_multiple_of(frames_per_group) {
            warnings.push("the last group is only partly filled with frames".into());
        }
        let groups = frames.div_ceil(frames_per_group);
        let stored_samples = frames
            .checked_mul(pts_per_frame)
            .ok_or_else(|| Error::Format("FRAMES * PTS_PER_FRAME overflows".into()))?;

        let mut layout = Layout {
            byte_order,
            data_type,
            header_size,
            channels,
            pts_per_frame,
            pts_per_group,
            frames,
            frames_per_group,
            groups,
            stored_samples,
            samples: stored_samples,
            delta_t,
        };
        let expected = groups
            .checked_mul(pts_per_group)
            .and_then(|x| x.checked_mul(channels))
            .and_then(|x| x.checked_mul(data_type.size()))
            .and_then(|x| x.checked_add(header_size))
            .ok_or_else(|| Error::Format("the data size overflows".into()))?;
        if storage.len() < expected {
            return Err(Error::Format(format!(
                "file truncated: the header describes {expected} bytes, the file has {}",
                storage.len()
            )));
        }
        if storage.len() > expected {
            warnings
                .push(format!("{} extra bytes after the data region", storage.len() - expected));
        }

        let mut list = Vec::with_capacity(channels);
        for i in 0..channels {
            let n = i + 1;
            let name = match header.get(&format!("DESC.CHAN_{n}")) {
                Some(d) if !d.is_empty() => strip_quotes(d).to_owned(),
                _ => {
                    warnings.push(format!("channel {n} has no DESC.CHAN_{n}"));
                    format!("Channel {n}")
                }
            };
            let scale = match (data_type, header.number(&format!("SCALE.CHAN_{n}"))) {
                (DataType::FloatingPoint, _) => 1.0,
                (DataType::ShortInteger, Some(s)) if s.is_finite() => s,
                (DataType::ShortInteger, _) => {
                    warnings.push(format!("channel {n} has no valid SCALE.CHAN_{n}; using 1"));
                    1.0
                }
            };
            list.push(Channel {
                index: i,
                name,
                unit: header
                    .get(&format!("UNITS.CHAN_{n}"))
                    .map(strip_quotes)
                    .unwrap_or("")
                    .to_owned(),
                scale,
                lower_limit: header.number(&format!("LOWER_LIMIT.CHAN_{n}")),
                upper_limit: header.number(&format!("UPPER_LIMIT.CHAN_{n}")),
                map: header.integer(&format!("MAP.CHAN_{n}")),
            });
        }

        let mut file = Rpc3File {
            storage,
            header,
            layout: layout.clone(),
            channels: list,
            warnings,
            stripped: 0,
        };

        match file.header.get("SAMPLES") {
            Some(text) => match header::parse_number(text) {
                Some(s) if s.fract() == 0.0 && s >= 0.0 && s as usize <= stored_samples => {
                    layout.samples = s as usize;
                }
                _ => {
                    return Err(Error::Format(format!(
                        "SAMPLES={text} must be a whole number in [0, FRAMES*PTS_PER_FRAME={stored_samples}]"
                    )))
                }
            },
            None if options.strip_padding => {
                let tail = file.padding_tail();
                layout.samples = stored_samples - tail;
                file.stripped = tail;
            }
            None => {}
        }
        file.layout = layout;
        Ok(file)
    }

    /// The reference's padding rule: per channel, how many of the values before the last
    /// (within the last PTS_PER_GROUP - 1) equal it, without a break; the least over all
    /// channels. Compared as stored, bit for bit (integers before scaling): a run of the same
    /// NaN at the end is padding like any other value, which it would not be compared as floats.
    fn padding_tail(&self) -> usize {
        let l = &self.layout;
        let max_tail = l.pts_per_group.saturating_sub(1);
        if l.channels == 0 || l.stored_samples == 0 || max_tail == 0 {
            return 0;
        }
        // The reference compares a[-max_tail:-1], only max_tail - 1 values, so a last group
        // holding one real sample kept one padding value (and groups of 2 were never
        // stripped). Looking at max_tail values gives the same result everywhere else.
        let start = l.stored_samples.saturating_sub(max_tail + 1);
        let mut tail = max_tail;
        let bytes: &[u8] = &self.storage;
        for c in 0..l.channels {
            let run = self.trailing_run_at(c, start, bytes);
            tail = tail.min(run);
            if tail == 0 {
                break;
            }
        }
        tail
    }

    /// Trailing run of channel `c` from `start` to the stored end, read from the map without a copy.
    fn trailing_run_at(&self, c: usize, start: usize, bytes: &[u8]) -> usize {
        let l = &self.layout;
        let end = l.stored_samples;
        if start >= end {
            return 0;
        }
        let last = self.sample_bits(c, end - 1, bytes);
        let mut run = 0;
        for k in (start..end - 1).rev() {
            if self.sample_bits(c, k, bytes) != last {
                break;
            }
            run += 1;
        }
        run
    }

    fn sample_bits(&self, c: usize, k: usize, bytes: &[u8]) -> u32 {
        let l = &self.layout;
        let off = l.offset(c, k);
        match l.data_type {
            DataType::ShortInteger => {
                let b = [bytes[off], bytes[off + 1]];
                let v = match l.byte_order {
                    ByteOrder::Little => i16::from_le_bytes(b),
                    ByteOrder::Big => i16::from_be_bytes(b),
                };
                v as u16 as u32
            }
            DataType::FloatingPoint => {
                let b = [bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]];
                match l.byte_order {
                    ByteOrder::Little => u32::from_le_bytes(b),
                    ByteOrder::Big => u32::from_be_bytes(b),
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        self.layout.samples
    }

    pub fn is_empty(&self) -> bool {
        self.layout.samples == 0
    }

    pub fn delta_t(&self) -> f64 {
        self.layout.delta_t
    }

    /// Stored values of channel `c` over `range` (indices up to the stored length, so the
    /// padding can be looked at too).
    pub fn read_raw(&self, c: usize, range: Range<usize>) -> Raw {
        let l = &self.layout;
        assert!(c < l.channels, "channel {c} of {}", l.channels);
        assert!(range.start <= range.end && range.end <= l.stored_samples);
        let n = range.end - range.start;
        let bytes: &[u8] = &self.storage;
        match l.data_type {
            DataType::ShortInteger => {
                let mut out = Vec::with_capacity(n);
                self.for_each_run(
                    c,
                    range,
                    |run| {
                        out.extend(run.as_chunks::<2>().0.iter().map(|b| match l.byte_order {
                            ByteOrder::Little => i16::from_le_bytes([b[0], b[1]]),
                            ByteOrder::Big => i16::from_be_bytes([b[0], b[1]]),
                        }))
                    },
                    bytes,
                );
                Raw::I16(out)
            }
            DataType::FloatingPoint => {
                let mut out = Vec::with_capacity(n);
                self.for_each_run(
                    c,
                    range,
                    |run| {
                        out.extend(run.as_chunks::<4>().0.iter().map(|b| {
                            let a = [b[0], b[1], b[2], b[3]];
                            match l.byte_order {
                                ByteOrder::Little => f32::from_le_bytes(a),
                                ByteOrder::Big => f32::from_be_bytes(a),
                            }
                        }))
                    },
                    bytes,
                );
                Raw::F32(out)
            }
        }
    }

    /// Call `f` with each contiguous byte run of channel `c` over `range`, in order.
    fn for_each_run(&self, c: usize, range: Range<usize>, mut f: impl FnMut(&[u8]), bytes: &[u8]) {
        let l = &self.layout;
        let size = l.data_type.size();
        let mut k = range.start;
        while k < range.end {
            let group_end = (k / l.pts_per_group + 1) * l.pts_per_group;
            let end = group_end.min(range.end);
            let off = l.offset(c, k);
            f(&bytes[off..off + (end - k) * size]);
            k = end;
        }
    }

    /// Physical values of channel `c` over `range` of its samples, as f32 like the reference
    /// (integers are scaled in f64, then rounded once to f32).
    pub fn read(&self, c: usize, range: Range<usize>) -> Result<Vec<f32>> {
        if c >= self.layout.channels {
            return Err(Error::Format(format!("no channel {c}")));
        }
        if range.start > range.end || range.end > self.layout.samples {
            return Err(Error::Format(format!(
                "range {}..{} outside 0..{}",
                range.start, range.end, self.layout.samples
            )));
        }
        Ok(match self.read_raw(c, range) {
            Raw::I16(v) => {
                let s = self.channels[c].scale;
                v.into_iter().map(|x| (x as f64 * s) as f32).collect()
            }
            Raw::F32(v) => v,
        })
    }

    /// Every sample of channel `c`.
    pub fn read_all(&self, c: usize) -> Result<Vec<f32>> {
        self.read(c, 0..self.layout.samples)
    }

    /// `DATE` as nanoseconds since the Unix epoch, if it parses. RPC dates carry no zone;
    /// they are taken as UTC.
    pub fn date_ns(&self) -> Option<i64> {
        self.header.get("DATE").and_then(parse_date)
    }
}

fn non_negative(header: &Header, key: &str) -> Result<usize> {
    let v = header.require_integer(key)?;
    usize::try_from(v).map_err(|_| Error::Format(format!("\"{key}\"={v} must not be negative")))
}

fn strip_quotes(s: &str) -> &str {
    let t = s.trim();
    t.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(t)
}

/// RPC dates: "22-Feb-2000 10:20:11", "22-02-2000 10:20:11", "2000-02-22T10:20:11" (the
/// reference writer), optionally with fractional seconds.
pub fn parse_date(text: &str) -> Option<i64> {
    let t = text.trim().trim_matches('"');
    let (date, time) = t.split_once(['T', ' ']).map_or((t, ""), |(d, r)| (d, r.trim()));
    let parts: Vec<&str> = date.split(['-', '/', '.']).collect();
    if parts.len() != 3 {
        return None;
    }
    const MONTHS: [&str; 12] =
        ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let month = |s: &str| -> Option<u32> {
        s.parse::<u32>().ok().or_else(|| {
            let l = s.to_ascii_lowercase();
            MONTHS.iter().position(|m| l.starts_with(m)).map(|i| i as u32 + 1)
        })
    };
    let (y, m, d) = if parts[0].len() == 4 {
        (parts[0].parse::<i64>().ok()?, month(parts[1])?, parts[2].parse::<u32>().ok()?)
    } else {
        let mut y = parts[2].parse::<i64>().ok()?;
        if parts[2].len() == 2 {
            y += if y < 70 { 2000 } else { 1900 };
        }
        (y, month(parts[1])?, parts[0].parse::<u32>().ok()?)
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut secs = 0f64;
    if !time.is_empty() {
        let t: Vec<&str> = time.trim_end_matches('Z').split(':').collect();
        if t.len() < 2 || t.len() > 3 {
            return None;
        }
        let h: f64 = t[0].parse().ok()?;
        let mi: f64 = t[1].parse().ok()?;
        let s: f64 = t.get(2).map_or(Some(0.0), |s| s.parse().ok())?;
        if !(0.0..24.0).contains(&h) || !(0.0..60.0).contains(&mi) || !(0.0..61.0).contains(&s) {
            return None;
        }
        secs = h * 3600.0 + mi * 60.0 + s;
    }
    // Nanoseconds reach from 1677 to 2262; a year outside that is a slip of the writer's.
    if !(1600..=2300).contains(&y) {
        return None;
    }
    days_from_civil(y, m, d)
        .checked_mul(86_400_000_000_000)?
        .checked_add((secs * 1e9).round() as i64)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let base = 951_214_811_000_000_000; // 2000-02-22 10:20:11 UTC
        assert_eq!(parse_date("22-Feb-2000 10:20:11"), Some(base));
        assert_eq!(parse_date("22-Feb-2000  10:20:11"), Some(base));
        assert_eq!(parse_date("22-02-2000 10:20:11"), Some(base));
        assert_eq!(parse_date("2000-02-22T10:20:11"), Some(base));
        assert_eq!(parse_date("2000-02-22T10:20:11.5"), Some(base + 500_000_000));
        assert_eq!(parse_date("22-FEB-00 10:20:11"), Some(base));
        assert_eq!(
            parse_date("2000-02-22"),
            Some(base - (10 * 3600 + 20 * 60 + 11) * 1_000_000_000)
        );
        assert_eq!(parse_date("yesterday"), None);
        assert_eq!(parse_date("32-01-2000"), None);
        assert_eq!(parse_date("01-01-2299"), None, "later than nanoseconds reach");
        assert_eq!(parse_date("9999-12-31"), None);
        assert_eq!(parse_date("01-01-99999999999999"), None);
    }

    #[test]
    fn quotes() {
        assert_eq!(strip_quotes("\"Left axis\""), "Left axis");
        assert_eq!(strip_quotes("plain"), "plain");
    }
}
