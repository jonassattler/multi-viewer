//! Writing RPC III files the way the reference writer (`rpc3-file`) does: the same header
//! keys in the same order, integer scaling to ±32752, padding of the last group with each
//! channel's last value. Used by the tests to make exact files, and usable as an exporter.

use std::io::Write;

use crate::header::Header;
use crate::{ByteOrder, DataType, Error, Result};

/// The largest integer magnitude written; 2^15 - 16, as MTS and the reference use.
pub const INT_FULL_SCALE: f64 = 32752.0;

pub struct WriteChannel<'a> {
    pub name: &'a str,
    pub unit: &'a str,
    pub data: &'a [f64],
}

/// How to fill the last group past the end of a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pad {
    /// Repeat the channel's last value (the reference; lets a reader find the true end).
    LastValue,
    /// Zeros, as older MTS software does.
    Zero,
}

#[derive(Clone, Debug)]
pub struct WriteOptions {
    pub data_type: DataType,
    pub byte_order: ByteOrder,
    pub delta_t: f64,
    pub pts_per_frame: usize,
    pub pts_per_group: usize,
    /// Write the `SAMPLES` key (not MTS, but the reference writes it by default).
    pub samples_key: bool,
    pub pad: Pad,
    pub date: Option<String>,
    pub operation: String,
    /// More keys, written after the standard ones; may replace them.
    pub extra: Vec<(String, String)>,
}

impl Default for WriteOptions {
    fn default() -> Self {
        WriteOptions {
            data_type: DataType::ShortInteger,
            byte_order: ByteOrder::Little,
            delta_t: 1.0,
            pts_per_frame: 2048,
            pts_per_group: 2048,
            samples_key: true,
            pad: Pad::LastValue,
            date: None,
            operation: "multi-viewer rpc3".into(),
            extra: Vec::new(),
        }
    }
}

/// A number in the header: plain where that is short, else with an exponent.
fn number(x: f64) -> String {
    if x == 0.0 || (1e-4..1e15).contains(&x.abs()) {
        format!("{x}")
    } else {
        format!("{x:e}")
    }
}

/// The header and per-channel scales the data will be written with.
pub fn make_header(channels: &[WriteChannel<'_>], o: &WriteOptions) -> Result<(Header, Vec<f64>)> {
    if o.pts_per_frame == 0 || !o.pts_per_group.is_multiple_of(o.pts_per_frame) {
        return Err(Error::Format(
            "PTS_PER_GROUP must be a positive multiple of PTS_PER_FRAME".into(),
        ));
    }
    if !(o.delta_t.is_finite() && o.delta_t > 0.0) {
        return Err(Error::Format("DELTA_T must be positive".into()));
    }
    let samples = channels.iter().map(|c| c.data.len()).max().unwrap_or(0);
    let frames = samples.div_ceil(o.pts_per_frame);
    let mut h = Header::new();
    h.set(
        "FORMAT",
        match o.byte_order {
            ByteOrder::Little => "BINARY",
            ByteOrder::Big => "BINARY_IEEE_BIG_END",
        },
    );
    h.set(
        "DATA_TYPE",
        match o.data_type {
            DataType::ShortInteger => "SHORT_INTEGER",
            DataType::FloatingPoint => "FLOATING_POINT",
        },
    );
    h.set("FILE_TYPE", "TIME_HISTORY");
    if let Some(date) = &o.date {
        h.set("DATE", date.clone());
    }
    h.set("OPERATION", o.operation.clone());
    h.set("CHANNELS", channels.len().to_string());
    h.set("TIME_TYPE", "RESPONSE");
    h.set("DELTA_T", number(o.delta_t));
    h.set("PTS_PER_FRAME", o.pts_per_frame.to_string());
    h.set("PTS_PER_GROUP", o.pts_per_group.to_string());
    h.set("FRAMES", frames.to_string());
    if o.samples_key {
        h.set("SAMPLES", samples.to_string());
    }
    h.set("BYPASS_FILTER", "0");
    h.set("HALF_FRAMES", "0");
    h.set("INT_FULL_SCALE", (INT_FULL_SCALE as i64).to_string());
    h.set("REPEATS", "1");
    h.set("PART.CHAN_1", "1");
    h.set("PART.NCHAN_1", channels.len().to_string());
    h.set("PARTITIONS", "1");
    let mut scales = Vec::with_capacity(channels.len());
    for (i, ch) in channels.iter().enumerate() {
        let n = i + 1;
        let finite = ch.data.iter().copied().filter(|x| x.is_finite());
        let (min, max) =
            finite.fold((f64::INFINITY, -f64::INFINITY), |(a, b), x| (a.min(x), b.max(x)));
        let (min, max) = if min > max { (0.0, 0.0) } else { (min, max) };
        let scale = match o.data_type {
            DataType::ShortInteger => {
                let s = min.abs().max(max.abs()) / INT_FULL_SCALE;
                if s != 0.0 {
                    s
                } else {
                    1.0
                }
            }
            DataType::FloatingPoint => 1.0,
        };
        scales.push(scale);
        h.set(&format!("SCALE.CHAN_{n}"), number(scale));
        h.set(&format!("DESC.CHAN_{n}"), ch.name);
        h.set(&format!("LOWER_LIMIT.CHAN_{n}"), number(min));
        h.set(&format!("UPPER_LIMIT.CHAN_{n}"), number(max));
        h.set(&format!("MAP.CHAN_{n}"), n.to_string());
        h.set(&format!("UNITS.CHAN_{n}"), ch.unit);
    }
    for (k, v) in &o.extra {
        h.set(k, v.clone());
    }
    Ok((h, scales))
}

/// Write channels as an RPC III file. All channels share `delta_t`; shorter ones are padded.
pub fn write(mut out: impl Write, channels: &[WriteChannel<'_>], o: &WriteOptions) -> Result<()> {
    let (header, scales) = make_header(channels, o)?;
    out.write_all(&header.to_bytes()?)?;
    let samples = channels.iter().map(|c| c.data.len()).max().unwrap_or(0);
    let frames = samples.div_ceil(o.pts_per_frame);
    let frames_per_group = o.pts_per_group / o.pts_per_frame;
    let groups = frames.div_ceil(frames_per_group);
    let mut buf = Vec::with_capacity(o.pts_per_group * 4);
    for g in 0..groups {
        for (ch, &scale) in channels.iter().zip(&scales) {
            buf.clear();
            let pad = match o.pad {
                Pad::LastValue => ch.data.last().copied().unwrap_or(0.0),
                Pad::Zero => 0.0,
            };
            for k in g * o.pts_per_group..(g + 1) * o.pts_per_group {
                let x = ch.data.get(k).copied().unwrap_or(pad);
                match o.data_type {
                    DataType::ShortInteger => {
                        // numpy's round() rounds half to even; so does this.
                        let q =
                            (x / scale).round_ties_even().clamp(-INT_FULL_SCALE, INT_FULL_SCALE);
                        let q = q as i16;
                        buf.extend_from_slice(&match o.byte_order {
                            ByteOrder::Little => q.to_le_bytes(),
                            ByteOrder::Big => q.to_be_bytes(),
                        });
                    }
                    DataType::FloatingPoint => {
                        let f = x as f32;
                        buf.extend_from_slice(&match o.byte_order {
                            ByteOrder::Little => f.to_le_bytes(),
                            ByteOrder::Big => f.to_be_bytes(),
                        });
                    }
                }
            }
            out.write_all(&buf)?;
        }
    }
    Ok(())
}

/// [`write`] into memory.
pub fn to_bytes(channels: &[WriteChannel<'_>], o: &WriteOptions) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    write(&mut out, channels, o)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_fit_and_parse() {
        for x in [0.0, 1.0, 0.002, 3.05e-5, 1e-300, -2.5e20, 32752.0] {
            let s = number(x);
            assert!(s.len() < 96, "{s}");
            assert_eq!(s.parse::<f64>().unwrap(), x);
        }
    }
}
