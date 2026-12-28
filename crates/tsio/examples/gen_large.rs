//! Large files, for checking that opening, reading and plotting stay fast: an MDF 4 file of
//! many channel groups, an RPC III file and a Parquet file, of thousands of series with
//! millions of samples each, an HDF5 file of hundreds of groups with a thousand datasets
//! each, a CSV file, and a drive of millions of positions with what was measured on it, for the
//! map. Written as a stream, so they need no memory of their size; the HDF5 file does.
//!
//! ```text
//! cargo run --release -p tsio --example gen_large -- DIR [mdf|rpc3|parquet|hdf5|csv|drive|all]
//!     [--channels N] [--samples M] [--groups G]
//! ```
//!
//! Defaults: MDF 20 groups of 100 int16 channels, 1 000 000 records each (about 4 GB);
//! RPC III 2000 channels of 1 000 000 samples (4 GB); Parquet 500 float columns of
//! 2 000 000 rows; HDF5 200 groups of 1000 float datasets with 200 values each; CSV 40 columns of
//! 1 000 000 rows (about 400 MB); the drive 4 000 000 positions and 8 series. `--channels` is the
//! channels of a group for MDF and HDF5, of the file otherwise.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const UNITS: [&str; 8] = ["V", "A", "rpm", "°C", "bar", "km/h", "N.m", "%"];

/// Cheap, varied signals: a sine with noise, steps, a random walk, a chirp.
struct Signal {
    kind: usize,
    phase: f64,
    freq: f64,
    walk: f64,
    rng: u64,
}

impl Signal {
    fn new(index: usize) -> Signal {
        Signal {
            kind: index % 4,
            phase: index as f64 * 0.37,
            freq: 0.2 + (index % 17) as f64 * 0.13,
            walk: 0.0,
            rng: 0x9E37_79B9_7F4A_7C15 ^ (index as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9),
        }
    }

    fn noise(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64 - 0.5
    }

    /// The value at time `t`, within about ±1.
    fn at(&mut self, t: f64) -> f64 {
        match self.kind {
            0 => {
                0.8 * (std::f64::consts::TAU * self.freq * t + self.phase).sin()
                    + 0.1 * self.noise()
            }
            1 => {
                if ((t * self.freq * 0.25 + self.phase).floor() as i64) % 2 == 0 {
                    0.7
                } else {
                    -0.4
                }
            }
            2 => {
                self.walk = (self.walk + 0.01 * self.noise()).clamp(-1.0, 1.0);
                self.walk
            }
            _ => 0.6 * (std::f64::consts::TAU * self.freq * t * (1.0 + t * 0.002)).sin(),
        }
    }
}

fn quantise(x: f64) -> i16 {
    (x * 30000.0).round().clamp(-32767.0, 32767.0) as i16
}

// --- MDF 4 ---------------------------------------------------------------------------------

struct Blocks {
    out: BufWriter<File>,
    pos: u64,
}

impl Blocks {
    fn align(&mut self) -> std::io::Result<()> {
        while !self.pos.is_multiple_of(8) {
            self.out.write_all(&[0])?;
            self.pos += 1;
        }
        Ok(())
    }

    fn raw(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.out.write_all(bytes)?;
        self.pos += bytes.len() as u64;
        Ok(())
    }

    /// A block's header and links; its data is written after, `data_len` bytes of it.
    fn head(&mut self, id: &[u8; 4], links: &[u64], data_len: u64) -> std::io::Result<u64> {
        self.align()?;
        let at = self.pos;
        let mut h = Vec::with_capacity(24 + 8 * links.len());
        h.extend_from_slice(id);
        h.extend_from_slice(&[0; 4]);
        h.extend_from_slice(&(24 + 8 * links.len() as u64 + data_len).to_le_bytes());
        h.extend_from_slice(&(links.len() as u64).to_le_bytes());
        for l in links {
            h.extend_from_slice(&l.to_le_bytes());
        }
        self.raw(&h)?;
        Ok(at)
    }

    fn block(&mut self, id: &[u8; 4], links: &[u64], data: &[u8]) -> std::io::Result<u64> {
        let at = self.head(id, links, data.len() as u64)?;
        self.raw(data)?;
        Ok(at)
    }

    fn tx(&mut self, s: &str) -> std::io::Result<u64> {
        let mut d = s.as_bytes().to_vec();
        d.push(0);
        self.block(b"##TX", &[], &d)
    }

    /// Set link `link` of the block at `block`, which is written already.
    fn patch(&mut self, block: u64, link: usize, value: u64) -> std::io::Result<()> {
        self.out.flush()?;
        let f = self.out.get_mut();
        f.seek(SeekFrom::Start(block + 24 + 8 * link as u64))?;
        f.write_all(&value.to_le_bytes())?;
        f.seek(SeekFrom::Start(self.pos))?;
        Ok(())
    }
}

fn write_mdf(path: &Path, groups: usize, channels: usize, records: usize) -> std::io::Result<()> {
    let mut w = Blocks { out: BufWriter::with_capacity(1 << 22, File::create(path)?), pos: 0 };
    let mut id = Vec::new();
    id.extend_from_slice(b"MDF     4.10    gen     ");
    id.extend_from_slice(&[0; 4]);
    id.extend_from_slice(&410u16.to_le_bytes());
    id.resize(64, 0);
    w.raw(&id)?;
    let mut hd = Vec::new();
    hd.extend_from_slice(&1_700_000_000_000_000_000u64.to_le_bytes());
    hd.extend_from_slice(&[0; 8]);
    hd.extend_from_slice(&[0; 16]);
    let hd_addr = w.block(b"##HD", &[0; 6], &hd)?;
    let fh_md = {
        let text = "<FHcomment><TX>large test file</TX><tool_id>gen_large</tool_id>\
                    <tool_vendor>-</tool_vendor><tool_version>0</tool_version></FHcomment>\0";
        w.block(b"##MD", &[], text.as_bytes())?
    };
    let mut fh = Vec::new();
    fh.extend_from_slice(&1_700_000_000_000_000_000u64.to_le_bytes());
    fh.extend_from_slice(&[0; 8]);
    let fh_addr = w.block(b"##FH", &[0, fh_md], &fh)?;
    w.patch(hd_addr, 1, fh_addr)?;

    let rec = 8 + 2 * channels;
    let per_block = ((16 << 20) / rec).max(1);
    let dt = 0.001;
    let mut prev_dg: Option<u64> = None;
    for g in 0..groups {
        let started = Instant::now();
        // The channels, last first, so that each links the one after it.
        let mut next_cn = 0u64;
        for c in (0..=channels).rev() {
            let (name, unit, cc, data_type, offset, bits, kind, sync) = if c == 0 {
                (format!("time_{g:02}"), "s".to_owned(), 0, 4u8, 0u32, 64u32, 2u8, 1u8)
            } else {
                let i = g * channels + c - 1;
                let unit = UNITS[i % UNITS.len()];
                let scale = [1.0 / 3000.0, 0.01, 0.25, 0.005][i % 4];
                let mut d = vec![1u8, 0];
                d.extend_from_slice(&0u16.to_le_bytes());
                d.extend_from_slice(&0u16.to_le_bytes());
                d.extend_from_slice(&2u16.to_le_bytes());
                d.extend_from_slice(&[0; 16]);
                d.extend_from_slice(&(i as f64 * 0.1).to_bits().to_le_bytes());
                d.extend_from_slice(&f64::to_bits(scale).to_le_bytes());
                let cc = w.block(b"##CC", &[0, 0, 0, 0], &d)?;
                let name = format!("G{g:02}.Signal_{:04}", c - 1);
                (name, unit.to_owned(), cc, 2u8, 8 + 2 * (c as u32 - 1), 16u32, 0u8, 0u8)
            };
            let name = w.tx(&name)?;
            let unit = w.tx(&unit)?;
            let mut d = vec![kind, sync, data_type, 0];
            d.extend_from_slice(&offset.to_le_bytes());
            d.extend_from_slice(&bits.to_le_bytes());
            d.extend_from_slice(&0u32.to_le_bytes());
            d.extend_from_slice(&0u32.to_le_bytes());
            d.extend_from_slice(&[0; 4]);
            d.extend_from_slice(&[0; 48]);
            next_cn = w.block(b"##CN", &[next_cn, 0, name, 0, cc, 0, unit, 0], &d)?;
        }
        let acq = w.tx(&format!("Group {g:02}"))?;
        let mut d = Vec::new();
        d.extend_from_slice(&0u64.to_le_bytes());
        d.extend_from_slice(&(records as u64).to_le_bytes());
        d.extend_from_slice(&0u16.to_le_bytes());
        d.extend_from_slice(&0u16.to_le_bytes());
        d.extend_from_slice(&[0; 4]);
        d.extend_from_slice(&(rec as u32).to_le_bytes());
        d.extend_from_slice(&0u32.to_le_bytes());
        let cg = w.block(b"##CG", &[0, next_cn, acq, 0, 0, 0], &d)?;

        // The records, in DT blocks of about 16 MiB, listed by one DL block.
        let mut signals: Vec<Signal> =
            (0..channels).map(|c| Signal::new(g * channels + c)).collect();
        let mut blocks = Vec::new();
        let mut buf = Vec::with_capacity(per_block * rec);
        let mut r = 0;
        while r < records {
            let n = per_block.min(records - r);
            buf.clear();
            for k in r..r + n {
                let t = k as f64 * dt;
                buf.extend_from_slice(&t.to_le_bytes());
                for s in &mut signals {
                    buf.extend_from_slice(&quantise(s.at(t)).to_le_bytes());
                }
            }
            blocks.push((w.block(b"##DT", &[], &buf)?, (r * rec) as u64));
            r += n;
        }
        let mut links = vec![0u64];
        links.extend(blocks.iter().map(|b| b.0));
        let mut d = vec![0u8; 4];
        d.extend_from_slice(&(blocks.len() as u32).to_le_bytes());
        for b in &blocks {
            d.extend_from_slice(&b.1.to_le_bytes());
        }
        let dl = w.block(b"##DL", &links, &d)?;
        let dg = w.block(b"##DG", &[0, cg, dl, 0], &[0; 8])?;
        match prev_dg {
            Some(p) => w.patch(p, 0, dg)?,
            None => w.patch(hd_addr, 0, dg)?,
        }
        prev_dg = Some(dg);
        eprintln!("  group {g}: {:.1} s", started.elapsed().as_secs_f64());
    }
    w.out.flush()?;
    Ok(())
}

// --- RPC III -------------------------------------------------------------------------------

fn write_rpc3(path: &Path, channels: usize, samples: usize) -> std::io::Result<()> {
    use rpc3::writer::{make_header, WriteChannel, WriteOptions};
    let names: Vec<String> = (0..channels).map(|c| format!("Channel_{c:04}")).collect();
    let range = [-1.1, 1.1];
    let chans: Vec<WriteChannel<'_>> = names
        .iter()
        .enumerate()
        .map(|(i, n)| WriteChannel { name: n, unit: UNITS[i % UNITS.len()], data: &range })
        .collect();
    let o = WriteOptions {
        delta_t: 0.001,
        pts_per_frame: 1024,
        pts_per_group: 4096,
        extra: vec![
            ("FRAMES".into(), samples.div_ceil(1024).to_string()),
            ("SAMPLES".into(), samples.to_string()),
        ],
        ..WriteOptions::default()
    };
    let (header, scales) = make_header(&chans, &o).map_err(std::io::Error::other)?;
    let mut out = BufWriter::with_capacity(1 << 22, File::create(path)?);
    out.write_all(&header.to_bytes().map_err(std::io::Error::other)?)?;
    let mut signals: Vec<Signal> = (0..channels).map(Signal::new).collect();
    let frames = samples.div_ceil(1024);
    let groups = frames.div_ceil(4);
    let mut buf = Vec::with_capacity(4096 * 2);
    for g in 0..groups {
        for (s, scale) in signals.iter_mut().zip(&scales) {
            buf.clear();
            for k in g * 4096..(g + 1) * 4096 {
                let x = s.at(k as f64 * 0.001);
                let q = (x / scale).round().clamp(-32752.0, 32752.0) as i16;
                buf.extend_from_slice(&q.to_le_bytes());
            }
            out.write_all(&buf)?;
        }
    }
    out.flush()
}

// --- Parquet --------------------------------------------------------------------------------

fn write_parquet(path: &Path, columns: usize, rows: usize) -> std::io::Result<()> {
    use arrow_array::{ArrayRef, Float32Array, Float64Array, RecordBatch};
    use arrow_schema::{DataType, Field, Schema};
    use parquet::arrow::ArrowWriter;
    use parquet::basic::{Compression, ZstdLevel};
    use parquet::file::properties::WriterProperties;

    let mut fields = vec![Field::new("time", DataType::Float64, false)];
    for c in 0..columns {
        let mut f = Field::new(format!("signal_{c:04}"), DataType::Float32, false);
        f.set_metadata(std::collections::HashMap::from([(
            "unit".to_owned(),
            UNITS[c % UNITS.len()].to_owned(),
        )]));
        fields.push(f);
    }
    let schema = Arc::new(Schema::new(fields));
    let props = WriterProperties::builder()
        .set_compression(Compression::ZSTD(ZstdLevel::try_new(1).expect("level 1")))
        .set_max_row_group_row_count(Some(1 << 20))
        .build();
    let file = File::create(path)?;
    let mut writer =
        ArrowWriter::try_new(file, schema.clone(), Some(props)).map_err(std::io::Error::other)?;
    let mut signals: Vec<Signal> = (0..columns).map(Signal::new).collect();
    let batch = 1 << 16;
    let mut r = 0;
    while r < rows {
        let n = batch.min(rows - r);
        let t: Vec<f64> = (r..r + n).map(|k| k as f64 * 0.001).collect();
        let mut arrays: Vec<ArrayRef> = vec![Arc::new(Float64Array::from(t.clone()))];
        for s in &mut signals {
            let v: Vec<f32> = t.iter().map(|&t| s.at(t) as f32).collect();
            arrays.push(Arc::new(Float32Array::from(v)));
        }
        let b = RecordBatch::try_new(schema.clone(), arrays).map_err(std::io::Error::other)?;
        writer.write(&b).map_err(std::io::Error::other)?;
        r += n;
    }
    writer.close().map_err(std::io::Error::other)?;
    Ok(())
}

fn write_csv(path: &Path, columns: usize, rows: usize) -> std::io::Result<()> {
    let mut out = BufWriter::with_capacity(1 << 20, File::create(path)?);
    write!(out, "time [s]")?;
    for c in 0..columns {
        write!(out, ",signal_{c:04} [{}]", UNITS[c % UNITS.len()])?;
    }
    writeln!(out)?;
    let mut signals: Vec<Signal> = (0..columns).map(Signal::new).collect();
    for r in 0..rows {
        let t = r as f64 * 0.001;
        write!(out, "{t:.3}")?;
        for s in &mut signals {
            write!(out, ",{:.6}", s.at(t))?;
        }
        writeln!(out)?;
    }
    out.flush()
}

/// A drive at 100 positions a second that turns this way and that, and signals recorded on it.
fn write_drive(path: &Path, columns: usize, rows: usize) -> std::io::Result<()> {
    use arrow_array::{ArrayRef, Float32Array, Float64Array, RecordBatch};
    use arrow_schema::{DataType, Field, Schema};
    use parquet::arrow::ArrowWriter;

    let with_unit = |name: String, of: DataType, unit: &str| {
        let unit = std::collections::HashMap::from([("unit".to_owned(), unit.to_owned())]);
        Field::new(name, of, false).with_metadata(unit)
    };
    let mut fields = vec![
        with_unit("time".into(), DataType::Float64, "s"),
        with_unit("Latitude".into(), DataType::Float64, "deg"),
        with_unit("Longitude".into(), DataType::Float64, "deg"),
    ];
    let units = UNITS.iter().cycle().enumerate().take(columns);
    fields.extend(units.map(|(c, u)| with_unit(format!("signal_{c:04}"), DataType::Float32, u)));
    let schema = Arc::new(Schema::new(fields));
    let file = File::create(path)?;
    let mut writer =
        ArrowWriter::try_new(file, schema.clone(), None).map_err(std::io::Error::other)?;
    let mut signals: Vec<Signal> = (0..columns).map(Signal::new).collect();
    let mut turns = Signal::new(0);
    let (mut lat, mut lon, mut heading) = (50.0f64, 8.0f64, 0.0f64);
    let mut r = 0;
    while r < rows {
        let n = (1 << 16).min(rows - r);
        let t: Vec<f64> = (r..r + n).map(|k| k as f64 * 0.01).collect();
        let (mut lats, mut lons) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for t in &t {
            heading += 0.2 * turns.noise();
            let way = (20.0 + 10.0 * (t / 400.0).sin()) * 0.01;
            lat += way * heading.cos() / 111_320.0;
            lon += way * heading.sin() / (111_320.0 * lat.to_radians().cos());
            lats.push(lat);
            lons.push(lon);
        }
        let mut arrays: Vec<ArrayRef> = vec![
            Arc::new(Float64Array::from(t.clone())),
            Arc::new(Float64Array::from(lats)),
            Arc::new(Float64Array::from(lons)),
        ];
        for s in &mut signals {
            let v: Vec<f32> = t.iter().map(|&t| s.at(t) as f32).collect();
            arrays.push(Arc::new(Float32Array::from(v)));
        }
        let b = RecordBatch::try_new(schema.clone(), arrays).map_err(std::io::Error::other)?;
        writer.write(&b).map_err(std::io::Error::other)?;
        r += n;
    }
    writer.close().map_err(std::io::Error::other)?;
    Ok(())
}

fn write_hdf5(path: &Path, groups: usize, channels: usize, samples: usize) -> std::io::Result<()> {
    let mut file = hdf5_pure::FileBuilder::new();
    for g in 0..groups {
        let mut group = file.create_group(&format!("run_{g}"));
        let time: Vec<f64> = (0..samples).map(|i| i as f64 * 0.01).collect();
        let time = group.create_dataset("Time").with_f64_data(&time);
        time.set_attr("Unit", hdf5_pure::AttrValue::String("s".into()));
        for c in 0..channels {
            let mut signal = Signal::new(g * channels + c);
            let values: Vec<f32> =
                (0..samples).map(|i| signal.at(i as f64 * 0.01) as f32).collect();
            let data = group.create_dataset(&format!("signal_{c:04}")).with_f32_data(&values);
            data.set_attr("Unit", hdf5_pure::AttrValue::String(UNITS[c % UNITS.len()].into()));
        }
        file.add_group(group.finish());
    }
    std::fs::write(path, file.finish().map_err(std::io::Error::other)?)
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(dir) = args.first().map(PathBuf::from) else {
        eprintln!(
            "usage: gen_large DIR [mdf|rpc3|parquet|hdf5|csv|drive|all] [--channels N] [--samples M] [--groups G]"
        );
        std::process::exit(2);
    };
    let what = args.get(1).filter(|a| !a.starts_with("--")).map_or("all", String::as_str);
    let flag = |name: &str| -> Option<usize> {
        let i = args.iter().position(|a| a == name)?;
        args.get(i + 1)?.replace('_', "").parse().ok()
    };
    std::fs::create_dir_all(&dir)?;
    let all = what == "all";
    if all || what == "mdf" {
        let (g, c, m) = (
            flag("--groups").unwrap_or(20),
            flag("--channels").unwrap_or(100),
            flag("--samples").unwrap_or(1_000_000),
        );
        let p = dir.join("large.mf4");
        eprintln!("{}: {g} groups of {c} channels, {m} records", p.display());
        let t = Instant::now();
        write_mdf(&p, g, c, m)?;
        eprintln!("  {:.1} s", t.elapsed().as_secs_f64());
    }
    if all || what == "rpc3" {
        let (c, m) = (flag("--channels").unwrap_or(2000), flag("--samples").unwrap_or(1_000_000));
        let p = dir.join("large.rsp");
        eprintln!("{}: {c} channels, {m} samples", p.display());
        let t = Instant::now();
        write_rpc3(&p, c, m)?;
        eprintln!("  {:.1} s", t.elapsed().as_secs_f64());
    }
    if all || what == "parquet" {
        let (c, m) = (flag("--channels").unwrap_or(500), flag("--samples").unwrap_or(2_000_000));
        let p = dir.join("large.parquet");
        eprintln!("{}: {c} columns, {m} rows", p.display());
        let t = Instant::now();
        write_parquet(&p, c, m)?;
        eprintln!("  {:.1} s", t.elapsed().as_secs_f64());
    }
    if all || what == "hdf5" {
        let (g, c, m) = (
            flag("--groups").unwrap_or(200),
            flag("--channels").unwrap_or(1000),
            flag("--samples").unwrap_or(200),
        );
        let p = dir.join("large.h5");
        eprintln!("{}: {g} groups of {c} datasets, {m} values", p.display());
        let t = Instant::now();
        write_hdf5(&p, g, c, m)?;
        eprintln!("  {:.1} s", t.elapsed().as_secs_f64());
    }
    if all || what == "csv" {
        let (c, m) = (flag("--channels").unwrap_or(40), flag("--samples").unwrap_or(1_000_000));
        let p = dir.join("large.csv");
        eprintln!("{}: {c} columns, {m} rows", p.display());
        let t = Instant::now();
        write_csv(&p, c, m)?;
        eprintln!("  {:.1} s", t.elapsed().as_secs_f64());
    }
    if all || what == "drive" {
        let (c, m) = (flag("--channels").unwrap_or(8), flag("--samples").unwrap_or(4_000_000));
        let p = dir.join("drive.parquet");
        eprintln!("{}: {m} positions, {c} series", p.display());
        let t = Instant::now();
        write_drive(&p, c, m)?;
        eprintln!("  {:.1} s", t.elapsed().as_secs_f64());
    }
    Ok(())
}
