//! MDF 3.x block structure (also reads 2.x files, whose blocks are a subset).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::bytes::{slice, Cursor};
use crate::conversion::{formula, Conversion, ConversionKind, Target};
use crate::model::*;
use crate::text::Encoding;
use crate::v4::{DataGroupInfo, Parsed};
use crate::{Error, Result};

struct P<'a> {
    file: &'a [u8],
    enc: Encoding,
    big_endian: bool,
    warnings: Vec<String>,
    ccs: HashMap<u32, Arc<Conversion>>,
}

/// The bytes of the MDF 3 block at `addr` (two-letter ID, 16-bit size).
fn block<'a>(file: &'a [u8], addr: u32, id: &[u8; 2]) -> Result<&'a [u8]> {
    let head = slice(file, addr as u64, 4, "block header")?;
    if &head[..2] != id {
        return Err(Error::Format(format!(
            "expected a {} block at {addr:#x}, found {:?}",
            String::from_utf8_lossy(id),
            String::from_utf8_lossy(&head[..2])
        )));
    }
    let size = u16::from_le_bytes([head[2], head[3]]) as u64;
    if size < 4 {
        return Err(Error::Format(format!(
            "{} block at {addr:#x} has size {size}",
            String::from_utf8_lossy(id)
        )));
    }
    Ok(&slice(file, addr as u64, size, "block")?[4..])
}

pub(crate) fn parse(file: &[u8], big_endian: bool, enc: Encoding) -> Result<Parsed> {
    let mut p = P { file, enc, big_endian, warnings: Vec::new(), ccs: HashMap::new() };
    let hd = block(file, 64, b"HD")?;
    let mut c = Cursor::new(hd, "HD block");
    let first_dg = c.u32()?;
    let comment = c.u32()?;
    let _program = c.u32()?;
    let _n_dg = c.u16()?;
    let header = p.header(&mut c, comment);

    let mut groups = Vec::new();
    let mut dgs = Vec::new();
    let mut seen = HashSet::new();
    let mut next = first_dg;
    while next != 0 {
        if !seen.insert(next) {
            p.warnings.push(format!("data group list loops back to {next:#x}"));
            break;
        }
        let dg = match block(file, next, b"DG") {
            Ok(b) => b,
            Err(e) => {
                p.warnings.push(format!("data group list broken: {e}"));
                break;
            }
        };
        let mut c = Cursor::new(dg, "DG block");
        let r =
            (|| -> Result<_> { Ok((c.u32()?, c.u32()?, c.u32()?, c.u32()?, c.u16()?, c.u16()?)) })(
            );
        let Ok((dg_next, first_cg, _trigger, data, _n_cg, n_ids)) = r else {
            p.warnings.push(format!("data group at {next:#x} is truncated"));
            break;
        };
        next = dg_next;
        let n_ids = n_ids.min(2);
        let dg_index = dgs.len();
        let mut info = DataGroupInfo {
            data: data as u64,
            rec_id_size: (n_ids > 0) as u8,
            id_after: n_ids == 2,
            groups: Vec::new(),
            comment: String::new(),
            v3_len: Some(0),
        };
        let cgs = p.chain_cgs(first_cg);
        let mut total = 0u64;
        for (addr, block) in cgs {
            match p.group(block, dg_index, &info) {
                Ok(g) => {
                    total += g.cycles * (g.layout.data_bytes as u64 + n_ids as u64);
                    info.groups.push(groups.len());
                    groups.push(g);
                }
                Err(e) => p.warnings.push(format!("channel group at {addr:#x}: {e}")),
            }
        }
        info.v3_len = Some(total);
        dgs.push(info);
    }
    Ok(Parsed {
        header,
        groups,
        dgs,
        attachments: Vec::new(),
        events: Vec::new(),
        history: Vec::new(),
        warnings: p.warnings,
    })
}

impl<'a> P<'a> {
    fn text(&mut self, addr: u32) -> String {
        if addr == 0 {
            return String::new();
        }
        match block(self.file, addr, b"TX") {
            Ok(b) => self.enc.decode(b).trim_end().to_string(),
            Err(e) => {
                self.warnings.push(e.to_string());
                String::new()
            }
        }
    }

    fn fixed(&self, c: &mut Cursor, n: usize) -> Option<String> {
        c.take(n).ok().map(|b| self.enc.decode(b).trim().to_string())
    }

    fn header(&mut self, c: &mut Cursor, comment: u32) -> Header {
        let date = self.fixed(c, 10).unwrap_or_default();
        let time = self.fixed(c, 8).unwrap_or_default();
        let mut properties = Vec::new();
        for key in ["author", "organisation", "project", "subject"] {
            if let Some(v) = self.fixed(c, 32).filter(|v| !v.is_empty()) {
                properties.push((key.to_string(), v));
            }
        }
        let timestamp = c.opt(8, |c| c.u64());
        let utc_offset_h = c.opt(2, |c| c.i16());
        let quality = c.opt(2, |c| c.u16());
        if let Some(id) = self.fixed(c, 32).filter(|v| !v.is_empty()) {
            properties.push(("timer".into(), id));
        }
        if let Some(q) = quality {
            properties.push(("time quality class".into(), q.to_string()));
        }
        let mut h = Header { comment: self.text(comment), properties, ..Default::default() };
        match (timestamp.filter(|&t| t > 0), utc_offset_h) {
            (Some(ts), Some(off)) => {
                // Local time; the offset gives UTC.
                h.start_time_ns = (ts as i64).checked_sub(off as i64 * 3_600_000_000_000);
                h.tz_offset_min = off.checked_mul(60);
            }
            _ => {
                h.start_time_ns = civil_ns(&date, &time);
                h.local_time = true;
            }
        }
        h
    }

    fn chain_cgs(&mut self, first: u32) -> Vec<(u32, &'a [u8])> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut next = first;
        while next != 0 {
            if !seen.insert(next) {
                self.warnings.push(format!("channel group list loops back to {next:#x}"));
                break;
            }
            match block(self.file, next, b"CG") {
                Ok(b) => {
                    out.push((next, b));
                    next = u32::from_le_bytes(
                        b.get(..4).and_then(|s| s.try_into().ok()).unwrap_or([0; 4]),
                    );
                }
                Err(e) => {
                    self.warnings.push(format!("channel group list broken: {e}"));
                    break;
                }
            }
        }
        out
    }

    fn group(&mut self, b: &[u8], dg_index: usize, dg: &DataGroupInfo) -> Result<Group> {
        let mut c = Cursor::new(b, "CG block");
        let _next = c.u32()?;
        let first_cn = c.u32()?;
        let comment = c.u32()?;
        let record_id = c.u16()?;
        let _n_channels = c.u16()?;
        let record_size = c.u16()?;
        let cycles = c.u32()?;
        let mut channels = Vec::new();
        let mut seen = HashSet::new();
        let mut next = first_cn;
        while next != 0 {
            if !seen.insert(next) {
                self.warnings.push(format!("channel list loops back to {next:#x}"));
                break;
            }
            match self.channel(next) {
                Ok((ch, n)) => {
                    channels.push(ch);
                    next = n;
                }
                Err(e) => {
                    self.warnings.push(format!("channel at {next:#x}: {e}"));
                    break;
                }
            }
        }
        let master = channels.iter().position(|c: &Channel| c.kind == ChannelKind::Master);
        Ok(Group {
            data_group: dg_index,
            record_id: record_id as u64,
            name: String::new(),
            comment: self.text(comment),
            properties: Vec::new(),
            source: None,
            cycles: cycles as u64,
            channels,
            master,
            remote_master: None,
            flags: 0,
            path_separator: None,
            layout: Layout {
                rec_id_size: dg.rec_id_size,
                id_after: dg.id_after,
                data_bytes: record_size as u32,
                inval_bytes: 0,
            },
        })
    }

    fn channel(&mut self, addr: u32) -> Result<(Channel, u32)> {
        let b = block(self.file, addr, b"CN")?;
        let mut c = Cursor::new(b, "CN block");
        let next = c.u32()?;
        let cc = c.u32()?;
        let ce = c.u32()?;
        let _cd = c.u32()?;
        let comment = c.u32()?;
        let kind = c.u16()?;
        let short_name = self.fixed(&mut c, 32).unwrap_or_default();
        let description = self.fixed(&mut c, 128).unwrap_or_default();
        let start = c.u16()?;
        let bits = c.u16()?;
        let dtype = c.u16()?;
        let range_valid = c.u16()?;
        let min = c.f64()?;
        let max = c.f64()?;
        let rate = c.f64()?;
        let long_name = c.opt(4, |c| c.u32()).unwrap_or(0);
        let display_name = c.opt(4, |c| c.u32()).unwrap_or(0);
        let add_offset = c.opt(2, |c| c.u16()).unwrap_or(0);

        let long = self.text(long_name);
        let mut ch = Channel::new(if long.is_empty() { short_name.clone() } else { long });
        let comment = self.text(comment);
        ch.comment = if comment.is_empty() { description.clone() } else { comment };
        if !description.is_empty() {
            ch.properties.push(("description".into(), description));
        }
        if ch.name != short_name && !short_name.is_empty() {
            ch.properties.push(("short name".into(), short_name));
        }
        let display = self.text(display_name);
        ch.display_name = (!display.is_empty()).then_some(display);
        if rate != 0.0 {
            ch.properties.push(("sampling rate [s]".into(), rate.to_string()));
        }
        ch.kind = if kind == 1 { ChannelKind::Master } else { ChannelKind::Value };
        ch.sync = if kind == 1 { SyncKind::Time } else { SyncKind::None };
        let bit_pos = add_offset as u64 * 8 + start as u64;
        ch.byte_offset = (bit_pos / 8) as u32;
        ch.bit_offset = (bit_pos % 8) as u8;
        ch.bit_count = bits as u32;
        let be = self.big_endian;
        ch.data_type = match dtype {
            0 => DataType::UInt { big_endian: be },
            1 => DataType::Int { big_endian: be },
            2 | 3 => DataType::Float { big_endian: be },
            7 => DataType::Text(self.enc),
            8 => DataType::Bytes,
            9 => DataType::UInt { big_endian: true },
            10 => DataType::Int { big_endian: true },
            11 | 12 => DataType::Float { big_endian: true },
            13 => DataType::UInt { big_endian: false },
            14 => DataType::Int { big_endian: false },
            15 | 16 => DataType::Float { big_endian: false },
            t => DataType::Unsupported(t),
        };
        if range_valid != 0 {
            ch.value_range = Some((min, max));
        }
        if let Some(conv) = self.conversion(cc) {
            ch.unit = conv.unit.clone();
            ch.conversion = Some(conv);
        }
        ch.source = self.source(ce);
        Ok((ch, next))
    }

    fn source(&mut self, addr: u32) -> Option<SourceInfo> {
        if addr == 0 {
            return None;
        }
        let b = match block(self.file, addr, b"CE") {
            Ok(b) => b,
            Err(e) => {
                self.warnings.push(e.to_string());
                return None;
            }
        };
        let mut c = Cursor::new(b, "CE block");
        let kind = c.u16().ok()?;
        match kind {
            2 => {
                let module = c.u16().ok()?;
                let address = c.u32().ok()?;
                let desc = self.fixed(&mut c, 80).unwrap_or_default();
                let ecu = self.fixed(&mut c, 32).unwrap_or_default();
                Some(SourceInfo {
                    name: ecu,
                    path: desc,
                    kind: SourceKind::Ecu,
                    properties: vec![
                        ("module".into(), module.to_string()),
                        ("address".into(), format!("{address:#x}")),
                    ],
                    ..Default::default()
                })
            }
            19 => {
                let id = c.u32().ok()?;
                let channel = c.u32().ok()?;
                let message = self.fixed(&mut c, 36).unwrap_or_default();
                let sender = self.fixed(&mut c, 36).unwrap_or_default();
                Some(SourceInfo {
                    name: sender,
                    path: message.clone(),
                    kind: SourceKind::Bus,
                    bus: BusType::Can,
                    properties: vec![
                        ("CAN id".into(), format!("{id:#x}")),
                        ("CAN channel".into(), channel.to_string()),
                        ("message".into(), message),
                    ],
                    ..Default::default()
                })
            }
            k => {
                self.warnings.push(format!("source extension of type {k} not understood"));
                None
            }
        }
    }

    fn conversion(&mut self, addr: u32) -> Option<Arc<Conversion>> {
        if addr == 0 {
            return None;
        }
        if let Some(c) = self.ccs.get(&addr) {
            return Some(c.clone());
        }
        let cc = match self.read_cc(addr) {
            Ok(c) => Arc::new(c),
            Err(e) => {
                self.warnings.push(format!("conversion at {addr:#x}: {e}"));
                Arc::new(Conversion::new(ConversionKind::Unsupported(e.to_string())))
            }
        };
        self.ccs.insert(addr, cc.clone());
        Some(cc)
    }

    fn read_cc(&mut self, addr: u32) -> Result<Conversion> {
        let b = block(self.file, addr, b"CC")?;
        let mut c = Cursor::new(b, "CC block");
        let range_valid = c.u16()?;
        let min = c.f64()?;
        let max = c.f64()?;
        let unit = self.fixed(&mut c, 20).unwrap_or_default();
        let kind = c.u16()?;
        let n = c.opt(2, |c| c.u16()).unwrap_or(0) as usize;
        let params =
            |c: &mut Cursor, k: usize| -> Result<Vec<f64>> { (0..k).map(|_| c.f64()).collect() };
        let kind = match kind {
            0 => {
                let p = params(&mut c, 2)?;
                ConversionKind::Linear { a: p[1], b: p[0] }
            }
            1 | 2 => {
                let p = params(&mut c, 2 * n)?;
                let pairs = p.as_chunks::<2>().0.iter().map(|x| (x[0], x[1])).collect();
                if kind == 1 {
                    ConversionKind::TableInterp(pairs)
                } else {
                    ConversionKind::Table(pairs)
                }
            }
            6 => ConversionKind::Polynomial(params(&mut c, 6)?.try_into().expect("six values")),
            7 => ConversionKind::Exponential(params(&mut c, 7)?.try_into().expect("seven values")),
            8 => ConversionKind::Logarithmic(params(&mut c, 7)?.try_into().expect("seven values")),
            9 => ConversionKind::Rational(params(&mut c, 6)?.try_into().expect("six values")),
            10 => {
                let len = c.remaining().min(256);
                let text = self.enc.decode(c.take(len)?);
                formula(&text)
            }
            11 => {
                let mut entries = Vec::new();
                for _ in 0..n {
                    let v = c.f64()?;
                    let t = self.fixed(&mut c, 32).unwrap_or_default();
                    entries.push((v, Target::Text(t)));
                }
                ConversionKind::ValueToText { entries, default: Target::Text(String::new()) }
            }
            12 => {
                let mut entries = Vec::new();
                let mut default = Target::Text(String::new());
                for i in 0..n {
                    let lo = c.f64()?;
                    let hi = c.f64()?;
                    let tx = c.u32()?;
                    let t = Target::Text(self.text(tx));
                    if i == 0 {
                        default = t;
                    } else {
                        entries.push((lo, hi, t));
                    }
                }
                ConversionKind::RangeToText { entries, default }
            }
            132 => ConversionKind::Unsupported("date conversion".into()),
            133 => ConversionKind::Unsupported("time conversion".into()),
            65535 => ConversionKind::Identity,
            k => ConversionKind::Unsupported(format!("conversion type {k}")),
        };
        let mut cc = Conversion::new(kind);
        cc.unit = unit;
        cc.phys_range = (range_valid != 0).then_some((min, max));
        Ok(cc)
    }
}

/// `DD:MM:YYYY` and `HH:MM:SS` as nanoseconds since 1970 (in whatever zone they are given).
fn civil_ns(date: &str, time: &str) -> Option<i64> {
    let d: Vec<i64> = date.split(':').map(|s| s.trim().parse().ok()).collect::<Option<_>>()?;
    let t: Vec<i64> = time.split(':').map(|s| s.trim().parse().ok()).collect::<Option<_>>()?;
    let ([day, month, year], [h, m, s]) = (d.as_slice(), t.as_slice()) else { return None };
    if !(1..=12).contains(month) || !(1..=31).contains(day) {
        return None;
    }
    if !(0..=9999).contains(year) {
        return None;
    }
    let days = days_from_civil(*year, *month, *day);
    let secs = ((days * 24 + h) * 60 + m).checked_mul(60)?.checked_add(*s)?;
    secs.checked_mul(1_000_000_000)
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_ns("01:01:1970", "00:00:00"), Some(0));
        assert_eq!(civil_ns("01:01:1980", "00:00:01"), Some(315_532_801_000_000_000));
        assert_eq!(civil_ns("29:02:2024", "12:30:00"), Some(1_709_209_800_000_000_000));
        assert_eq!(civil_ns("", ""), None);
        assert_eq!(civil_ns("40:13:2000", "00:00:00"), None);
    }
}
