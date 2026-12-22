//! RPC III through the internal model: the files the RPC III crate writes, read as series.

use std::path::PathBuf;
use std::sync::Arc;

use rpc3::writer::to_bytes;
use rpc3::{WriteChannel, WriteOptions};
use tsmodel::*;

/// `bytes` as a file of the name `name`, opened.
fn open(name: &str, bytes: &[u8]) -> Arc<DatasetHandle> {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, bytes).unwrap();
    let (h, errors) = tsio::open_and_load(&path, &tsio::OpenOptions::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    h.dataset().validate().unwrap();
    h
}

fn three_channels(extra: &[(&str, &str)]) -> Vec<u8> {
    let force: Vec<f64> = (0..300).map(|i| (i as f64 * 0.1).sin() * 1000.0).collect();
    let ramp: Vec<f64> = (0..300).map(f64::from).collect();
    let still = vec![2.5; 300];
    let channels = [
        WriteChannel { name: "Force", unit: "N", data: &force },
        WriteChannel { name: "Ramp", unit: "mm", data: &ramp },
        WriteChannel { name: "Still", unit: "", data: &still },
    ];
    let options = WriteOptions {
        delta_t: 0.005,
        pts_per_frame: 128,
        pts_per_group: 256,
        date: Some("22-Feb-2000 10:20:11".into()),
        extra: extra.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())).collect(),
        ..Default::default()
    };
    to_bytes(&channels, &options).unwrap()
}

#[test]
fn channels_are_series_on_the_time_the_header_gives() {
    let h = open("three.rsp", &three_channels(&[]));
    let ds = h.dataset();
    assert_eq!(ds.origin.format, "RPC III");
    assert_eq!(ds.start_time_ns, Some(951_214_811_000_000_000));
    let names: Vec<&str> = ds.series.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Force", "Ramp", "Still"]);
    assert_eq!(ds.series[0].unit.raw.as_deref(), Some("N"));
    assert_eq!(ds.time_bases.len(), 1, "one time for all of them");
    assert_eq!(
        h.time(ds.series[0].time_base).unwrap(),
        TimeData::Uniform { start: 0.0, step: 0.005, len: 300 }
    );
    let ramp = h.series(SeriesId(1)).unwrap().to_f64().unwrap();
    assert!(ramp.iter().enumerate().all(|(i, x)| (x - i as f64).abs() < 0.01));
    let part = h.series_range(SeriesId(1), 250..260).unwrap().to_f64().unwrap();
    assert_eq!(part, ramp[250..260]);
    // Every key of the header is there to be read.
    assert_eq!(ds.metadata["PTS_PER_GROUP"].as_str(), Some("256"));
    assert!(ds.groups.is_empty(), "one partition is no group");
}

#[test]
fn partitions_are_groups() {
    let parts = [
        ("PARTITIONS", "2"),
        ("PART.CHAN_1", "1"),
        ("PART.NCHAN_1", "2"),
        ("PART.CHAN_2", "3"),
        ("PART.NCHAN_2", "1"),
    ];
    let h = open("partitions.rsp", &three_channels(&parts));
    let ds = h.dataset();
    let groups: Vec<Option<&str>> = ds
        .series
        .iter()
        .map(|s| s.group.and_then(|g| ds.group(g)).map(|g| g.name.as_str()))
        .collect();
    assert_eq!(groups, [Some("Partition 1"), Some("Partition 1"), Some("Partition 2")]);
}

#[test]
fn partitions_that_are_nonsense_are_left_out() {
    let parts = [
        ("PARTITIONS", "8E+15"),
        ("PART.CHAN_1", "1"),
        ("PART.NCHAN_1", "8E+15"),
        ("PART.CHAN_2", "8E+15"),
        ("PART.NCHAN_2", "8E+15"),
    ];
    let h = open("nonsense.rsp", &three_channels(&parts));
    let ds = h.dataset();
    assert_eq!(ds.groups.len(), 1);
    assert!(ds.series.iter().all(|s| s.group == Some(GroupId(0))));
}
