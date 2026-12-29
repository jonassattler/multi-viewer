//! RPC III into the internal model: one uniform time base (DELTA_T) shared by every channel,
//! the whole header as metadata, partitions as groups.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use rpc3::{DataType, ReadOptions, Rpc3File};
use tsmodel::{
    Context, DType, Data, Dataset, GroupId, GroupKind, MetaValue, Origin, Result, SeriesId,
    SeriesInfo, Source, TimeBase, TimeBaseId, Unit, Values,
};

fn err(e: rpc3::Error) -> tsmodel::Error {
    match e {
        rpc3::Error::Io(io) => tsmodel::Error::Io(io),
        rpc3::Error::Unsupported(m) => tsmodel::Error::Unsupported(m),
        rpc3::Error::Format(m) => tsmodel::Error::Format(m),
    }
}

pub struct Rpc3Source {
    file: Rpc3File,
}

pub fn open(path: &Path) -> Result<(Dataset, Arc<dyn Source>)> {
    let file = Rpc3File::open(path, ReadOptions::default()).map_err(err)?;
    let dataset = describe(&file, Origin::from_path(path, "RPC III"));
    Ok((dataset, Arc::new(Rpc3Source { file })))
}

/// The dataset of an opened file (separate from `open` so tests can use in-memory files).
pub fn describe(file: &Rpc3File, mut origin: Origin) -> Dataset {
    origin.format_version =
        file.header.get("FILE_TYPE").map(|t| match file.header.get("TIME_TYPE") {
            Some(tt) => format!("{t} / {tt}"),
            None => t.to_owned(),
        });
    let mut ds = Dataset::new(origin);
    ds.start_time_ns = file.date_ns();
    for (k, v) in file.header.params() {
        ds.metadata.insert(k.clone(), MetaValue::Text(v.clone()));
    }
    if file.stripped > 0 {
        ds.metadata.insert(
            "padding stripped".into(),
            MetaValue::Text(format!(
                "{} samples (no SAMPLES key: trailing repeats of the last value were removed)",
                file.stripped
            )),
        );
    }
    ds.warnings.extend(file.warnings.iter().cloned());

    let mut tb = TimeBase::uniform(TimeBaseId(0), "time", file.len() as u64, 0.0, file.delta_t());
    tb.note = Some(format!("DELTA_T = {} s from the header", file.delta_t()));
    let tb = ds.add_time_base(tb);

    let groups = partitions(file, &mut ds);
    for ch in &file.channels {
        let mut s = SeriesInfo::new(SeriesId(0), &ch.name, DType::F32, file.len() as u64, tb);
        s.unit = Unit::from_raw(&ch.unit);
        s.group = groups.iter().find(|(r, _)| r.contains(&ch.index)).map(|(_, g)| *g);
        s.conversion = Some(match file.layout.data_type {
            DataType::ShortInteger => format!("int16 × SCALE ({})", ch.scale),
            DataType::FloatingPoint => "float32, unscaled".into(),
        });
        let n = ch.index + 1;
        s.metadata.insert("channel".into(), MetaValue::UInt(n as u64));
        if let Some(v) = ch.lower_limit {
            s.metadata.insert("LOWER_LIMIT".into(), MetaValue::Float(v));
        }
        if let Some(v) = ch.upper_limit {
            s.metadata.insert("UPPER_LIMIT".into(), MetaValue::Float(v));
        }
        if let Some(v) = ch.map {
            s.metadata.insert("MAP".into(), MetaValue::Int(v));
        }
        s.metadata.insert("SCALE".into(), MetaValue::Float(ch.scale));
        ds.add_series(s);
    }
    ds
}

/// Groups for the header's partitions (PARTITIONS, PART.CHAN_n, PART.NCHAN_n), when there is
/// more than one; channels outside every partition stay ungrouped.
fn partitions(file: &Rpc3File, ds: &mut Dataset) -> Vec<(Range<usize>, GroupId)> {
    let count = file.header.integer("PARTITIONS").unwrap_or(1);
    if count <= 1 {
        return Vec::new();
    }
    // There is a channel in every partition at least, whatever the header counts.
    let count = count.min(file.channels.len() as i64);
    let mut out = Vec::new();
    for p in 1..=count {
        let first = file.header.integer(&format!("PART.CHAN_{p}")).unwrap_or(1);
        let n = file.header.integer(&format!("PART.NCHAN_{p}")).unwrap_or(0);
        if first < 1 || n < 1 {
            continue;
        }
        let start = (first - 1) as usize;
        if start >= file.channels.len() {
            continue;
        }
        let range = start..(start + n as usize).min(file.channels.len());
        let g = ds.add_group(&format!("Partition {p}"), GroupKind::Channels, None);
        out.push((range, g));
    }
    out
}

impl Source for Rpc3Source {
    fn check(&self) -> Result<()> {
        self.file.check().map_err(err)
    }

    fn read_series(
        &self,
        _ctx: &dyn Context,
        id: SeriesId,
        range: Option<Range<u64>>,
    ) -> Result<Values> {
        let c = id.0 as usize;
        let range = range.map_or(0..self.file.len(), |r| r.start as usize..r.end as usize);
        Ok(Data::F32(self.file.read(c, range).map_err(err)?).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpc3::writer::{to_bytes, WriteChannel, WriteOptions};
    use tsmodel::{Confidence, DatasetHandle, TimeData};

    #[test]
    fn channels_share_one_uniform_time_base() {
        let a: Vec<f64> = (0..1000).map(|i| i as f64).collect();
        let b: Vec<f64> = a.iter().map(|x| x * 2.0).collect();
        let o = WriteOptions {
            delta_t: 0.01,
            date: Some("22-Feb-2000 10:20:11".into()),
            extra: vec![
                ("PARTITIONS".into(), "2".into()),
                ("PART.CHAN_2".into(), "2".into()),
                ("PART.NCHAN_2".into(), "1".into()),
                ("PART.NCHAN_1".into(), "1".into()),
            ],
            ..Default::default()
        };
        let chans = [
            WriteChannel { name: "a", unit: "km/h", data: &a },
            WriteChannel { name: "b", unit: "°C", data: &b },
        ];
        let file =
            Rpc3File::from_bytes(to_bytes(&chans, &o).unwrap(), ReadOptions::default()).unwrap();
        let ds = describe(&file, Origin::from_path("mem.rsp", "RPC III"));
        ds.validate().unwrap();
        assert_eq!(ds.time_bases.len(), 1);
        assert_eq!(ds.time_bases[0].confidence, Confidence::Certain);
        assert_eq!(ds.series[1].unit.ucum.as_deref(), Some("Cel"));
        assert_eq!(ds.groups.len(), 2);
        assert_eq!(ds.series[1].group, Some(GroupId(1)));
        assert_eq!(ds.start_time_ns, Some(951_214_811_000_000_000));
        assert_eq!(ds.metadata["DELTA_T"], MetaValue::Text("0.01".into()));

        let h = DatasetHandle::new(ds, Arc::new(Rpc3Source { file }));
        assert_eq!(
            h.time_of(SeriesId(0)).unwrap(),
            TimeData::Uniform { start: 0.0, step: 0.01, len: 1000 }
        );
        let v = h.series(SeriesId(1)).unwrap();
        assert_eq!(v.len(), 1000);
        assert!((v.data.get_f64(999).unwrap() - 1998.0).abs() < 0.04);
        let r = h.series_range(SeriesId(0), 10..20).unwrap();
        assert_eq!(r.len(), 10);
    }
}
