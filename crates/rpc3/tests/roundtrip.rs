#![allow(clippy::needless_range_loop)]
//! Files written the reference's way and read back: every data type, byte order, group
//! geometry and length, padding rule, and range.

use proptest::prelude::*;
use rpc3::writer::{to_bytes, Pad};
use rpc3::*;

fn ch<'a>(name: &'a str, unit: &'a str, data: &'a [f64]) -> WriteChannel<'a> {
    WriteChannel { name, unit, data }
}

/// What the reader must return for `x` written with `scale`: the quantised value, rounded
/// once to f32.
fn quantised(x: f64, scale: f64) -> f32 {
    ((x / scale).round_ties_even().clamp(-32752.0, 32752.0) * scale) as f32
}

fn read(bytes: Vec<u8>) -> Rpc3File {
    Rpc3File::from_bytes(bytes, ReadOptions::default()).unwrap()
}

#[test]
fn integer_round_trip_matches_quantisation() {
    let a: Vec<f64> = (0..5000).map(|i| (i as f64 * 0.01).sin() * 3.0 + 1.2).collect();
    let b: Vec<f64> = (0..5000).map(|i| i as f64 - 2500.0).collect();
    let o = WriteOptions { delta_t: 0.002, ..Default::default() };
    let f = read(to_bytes(&[ch("Sinus", "m/s²", &a), ch("Ramp", "N", &b)], &o).unwrap());
    assert_eq!(f.len(), 5000);
    assert_eq!(f.channels[0].name, "Sinus");
    assert_eq!(f.channels[0].unit, "m/s²");
    assert_eq!(f.delta_t(), 0.002);
    assert_eq!(f.stripped, 0, "SAMPLES is written, nothing to strip");
    for (c, data) in [(0, &a), (1, &b)] {
        let scale = f.channels[c].scale;
        let got = f.read_all(c).unwrap();
        for (i, (&x, &y)) in data.iter().zip(&got).enumerate() {
            assert_eq!(y, quantised(x, scale), "channel {c} sample {i}");
            assert!((y as f64 - x).abs() <= scale * 0.5 + 1e-6 * x.abs(), "within half a step");
        }
    }
}

#[test]
fn float_round_trip_is_exact_in_f32_both_byte_orders() {
    let a: Vec<f64> = (0..3000).map(|i| (i as f64).sqrt() * 1e-20 - 7.0).collect();
    for byte_order in [ByteOrder::Little, ByteOrder::Big] {
        let o = WriteOptions {
            data_type: DataType::FloatingPoint,
            byte_order,
            pts_per_frame: 256,
            pts_per_group: 1024,
            ..Default::default()
        };
        let f = read(to_bytes(&[ch("x", "", &a)], &o).unwrap());
        assert_eq!(f.layout.byte_order, byte_order);
        assert_eq!(f.channels[0].scale, 1.0);
        let got = f.read_all(0).unwrap();
        assert_eq!(got, a.iter().map(|&x| x as f32).collect::<Vec<_>>());
    }
}

#[test]
fn padding_is_stripped_like_the_reference() {
    // The reference's own test: 57 samples in a group of 1024, no SAMPLES key.
    let data: Vec<f64> = (0..57).map(|i| i as f64 / 56.0).collect();
    let chans: Vec<_> = (0..4).map(|_| ch("Accel", "m/s²", &data)).collect();
    let o = WriteOptions {
        pts_per_frame: 1024,
        pts_per_group: 1024,
        samples_key: false,
        ..Default::default()
    };
    let bytes = to_bytes(&chans, &o).unwrap();
    let raw = Rpc3File::from_bytes(bytes.clone(), ReadOptions { strip_padding: false }).unwrap();
    assert_eq!(raw.len(), 1024);
    let f = read(bytes);
    assert_eq!(f.len(), 57);
    assert_eq!(f.stripped, 1024 - 57);
}

#[test]
fn a_single_real_sample_in_the_last_group_loses_all_its_padding() {
    // 129 samples in groups of 128: the last group is 1 real value and 127 copies of it.
    let a: Vec<f64> = (0..129).map(|i| i as f64).collect();
    let o = WriteOptions {
        pts_per_frame: 128,
        pts_per_group: 128,
        samples_key: false,
        ..Default::default()
    };
    let f = read(to_bytes(&[ch("a", "", &a)], &o).unwrap());
    assert_eq!(f.len(), 129);
    // The smallest groups too.
    let o = WriteOptions {
        pts_per_frame: 2,
        pts_per_group: 2,
        samples_key: false,
        ..Default::default()
    };
    let f = read(to_bytes(&[ch("a", "", &a)], &o).unwrap());
    assert_eq!(f.len(), 129);
}

#[test]
fn stripping_takes_the_shortest_run_over_channels() {
    // Channel b ends in a real constant run; channel a does not, so only padding goes.
    let a: Vec<f64> = (0..100).map(|i| i as f64).collect();
    let mut b = vec![1.0; 100];
    b[10] = 5.0;
    let o = WriteOptions {
        pts_per_frame: 128,
        pts_per_group: 128,
        samples_key: false,
        ..Default::default()
    };
    let f = read(to_bytes(&[ch("a", "", &a), ch("b", "", &b)], &o).unwrap());
    assert_eq!(f.len(), 100);
    // Alone, b's real run is indistinguishable from padding: one value of it is kept.
    let f = read(to_bytes(&[ch("b", "", &b)], &o).unwrap());
    assert_eq!(f.len(), 12);
}

#[test]
fn a_run_of_nan_at_the_end_is_stripped_as_padding() {
    // Floats are compared by their bits: NaN is not equal to itself, and still is a run.
    let mut a: Vec<f64> = (0..100).map(|i| i as f64).collect();
    a[90..].fill(f64::NAN);
    for byte_order in [ByteOrder::Little, ByteOrder::Big] {
        let o = WriteOptions {
            data_type: DataType::FloatingPoint,
            byte_order,
            pts_per_frame: 128,
            pts_per_group: 128,
            samples_key: false,
            ..Default::default()
        };
        let bytes = to_bytes(&[ch("a", "", &a)], &o).unwrap();
        let raw =
            Rpc3File::from_bytes(bytes.clone(), ReadOptions { strip_padding: false }).unwrap();
        assert_eq!(raw.len(), 128);
        assert!(raw.read_all(0).unwrap()[90..].iter().all(|x| x.is_nan()));
        // As of any constant run, one value is kept: it cannot be told from padding.
        let f = read(bytes);
        assert_eq!((f.len(), f.stripped), (91, 37));
        let got = f.read_all(0).unwrap();
        assert!(got[90].is_nan() && got[..90].iter().all(|x| !x.is_nan()));
        // Beside a channel that ends otherwise only the padding goes.
        let b: Vec<f64> = (0..100).map(|i| -(i as f64)).collect();
        let f = read(to_bytes(&[ch("a", "", &a), ch("b", "", &b)], &o).unwrap());
        assert_eq!(f.len(), 100);
    }
}

#[test]
fn channels_of_different_lengths_are_padded_to_the_longest() {
    let long: Vec<f64> = (0..3000).map(|i| i as f64).collect();
    let short: Vec<f64> = (0..10).map(|i| -(i as f64)).collect();
    let f = read(
        to_bytes(&[ch("long", "", &long), ch("short", "", &short)], &WriteOptions::default())
            .unwrap(),
    );
    assert_eq!(f.len(), 3000);
    let s = f.read_all(1).unwrap();
    assert_eq!(s[9], quantised(-9.0, f.channels[1].scale));
    assert!(s[10..].iter().all(|&x| x == s[9]), "padded with the last value");
}

#[test]
fn ranges_equal_slices_of_the_whole() {
    let a: Vec<f64> = (0..10_000).map(|i| ((i * 7919) % 1000) as f64).collect();
    let b: Vec<f64> = a.iter().map(|x| -x).collect();
    let o = WriteOptions { pts_per_frame: 256, pts_per_group: 512, ..Default::default() };
    let f = read(to_bytes(&[ch("a", "", &a), ch("b", "", &b)], &o).unwrap());
    let whole = f.read_all(1).unwrap();
    for r in [0..0, 0..1, 511..513, 500..1600, 9999..10_000, 0..10_000, 1023..1024] {
        assert_eq!(f.read(1, r.clone()).unwrap(), whole[r.clone()], "{r:?}");
    }
    assert!(f.read(1, 0..10_001).is_err());
    assert!(f.read(2, 0..1).is_err());
}

#[test]
fn group_offsets_follow_the_documented_layout() {
    // Two channels, groups of 4: [a0..a3][b0..b3][a4..a7][b4..b7]...
    let a: Vec<f64> = (0..10).map(|i| i as f64).collect();
    let b: Vec<f64> = (0..10).map(|i| 100.0 + i as f64).collect();
    let o = WriteOptions {
        data_type: DataType::FloatingPoint,
        pts_per_frame: 2,
        pts_per_group: 4,
        ..Default::default()
    };
    let bytes = to_bytes(&[ch("a", "", &a), ch("b", "", &b)], &o).unwrap();
    let f = read(bytes.clone());
    let data = &bytes[f.layout.header_size..];
    let at = |i: usize| f32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    assert_eq!((at(0), at(3), at(4), at(7), at(8), at(12)), (0.0, 3.0, 100.0, 103.0, 4.0, 104.0));
    assert_eq!(f.layout.frames, 5);
    assert_eq!(f.layout.groups, 3);
    assert_eq!(data.len(), 3 * 4 * 2 * 4);
}

#[test]
fn header_values_and_metadata() {
    let a = [1.0, 2.0];
    let o = WriteOptions {
        date: Some("2000-02-22T10:20:11".into()),
        extra: vec![("MY_STR".into(), "Text".into()), ("MY_FLOAT".into(), "1.25".into())],
        ..Default::default()
    };
    let f = read(to_bytes(&[ch("Random äüöß", "m/s²", &a)], &o).unwrap());
    assert_eq!(f.channels[0].name, "Random äüöß");
    assert_eq!(f.header.get("MY_STR"), Some("Text"));
    assert_eq!(f.header.number("MY_FLOAT"), Some(1.25));
    assert_eq!(f.date_ns(), Some(951_214_811_000_000_000));
    assert_eq!(f.channels[0].map, Some(1));
    assert_eq!(f.channels[0].lower_limit, Some(1.0));
    assert!(f.warnings.is_empty(), "{:?}", f.warnings);
}

#[test]
fn empty_files() {
    let f = read(to_bytes(&[], &WriteOptions::default()).unwrap());
    assert_eq!(f.channels.len(), 0);
    assert_eq!(f.len(), 0);
    let e: [f64; 0] = [];
    let f = read(to_bytes(&[ch("e", "", &e)], &WriteOptions::default()).unwrap());
    assert_eq!(f.len(), 0);
    assert_eq!(f.read_all(0).unwrap(), Vec::<f32>::new());
}

fn header_with(edit: impl FnOnce(&mut Header)) -> Vec<u8> {
    let a: Vec<f64> = (0..100).map(|i| i as f64).collect();
    let o = WriteOptions { pts_per_frame: 64, pts_per_group: 64, ..Default::default() };
    let bytes = to_bytes(&[ch("a", "", &a)], &o).unwrap();
    let (mut h, size) = Header::parse(&bytes).unwrap();
    edit(&mut h);
    let mut out = h.to_bytes().unwrap();
    out.extend_from_slice(&bytes[size..]);
    out
}

fn open_err(bytes: Vec<u8>) -> String {
    Rpc3File::from_bytes(bytes, ReadOptions::default()).unwrap_err().to_string()
}

#[test]
fn malformed_headers_are_errors_with_reasons() {
    assert!(open_err(header_with(|h| {
        h.remove("DELTA_T");
    }))
    .contains("DELTA_T"));
    assert!(open_err(header_with(|h| h.set("DELTA_T", "-1"))).contains("DELTA_T"));
    assert!(open_err(header_with(|h| h.set("FORMAT", "ASCII"))).contains("ASCII"));
    assert!(open_err(header_with(|h| h.set("FORMAT", "EBCDIC"))).contains("EBCDIC"));
    assert!(open_err(header_with(|h| h.set("FILE_TYPE", "MATRIX"))).contains("MATRIX"));
    assert!(open_err(header_with(|h| h.set("DATA_TYPE", "DOUBLE"))).contains("DOUBLE"));
    assert!(open_err(header_with(|h| h.set("PTS_PER_GROUP", "100"))).contains("multiple"));
    assert!(open_err(header_with(|h| h.set("PTS_PER_FRAME", "0"))).contains("multiple"));
    assert!(open_err(header_with(|h| h.set("PTS_PER_GROUP", "0"))).contains("multiple"));
    assert!(open_err(header_with(|h| {
        h.set("CHANNELS", "1E+15");
        h.set("FRAMES", "0");
    }))
    .contains("more than a header can describe"));
    assert!(open_err(header_with(|h| h.set("FRAMES", "-2"))).contains("negative"));
    assert!(open_err(header_with(|h| h.set("FRAMES", "3"))).contains("truncated"));
    assert!(open_err(header_with(|h| h.set("SAMPLES", "1000"))).contains("SAMPLES"));
    assert!(open_err(header_with(|h| h.set("CHANNELS", "x"))).contains("CHANNELS"));
}

#[test]
fn lenient_where_a_viewer_should_be() {
    let f = read(header_with(|h| {
        h.remove("DESC.CHAN_1");
        h.set("TIME_TYPE", "SOMETHING");
    }));
    assert_eq!(f.channels[0].name, "Channel 1");
    assert_eq!(f.warnings.len(), 2, "{:?}", f.warnings);
    let mut more = header_with(|_| {});
    more.extend_from_slice(&[0; 7]);
    let f = read(more);
    assert!(f.warnings[0].contains("7 extra bytes"));
    // Integers spelled as floats, Fortran exponents.
    let f = read(header_with(|h| {
        h.set("PTS_PER_GROUP", "6.4E+01");
        h.set("DELTA_T", "1.0D-02");
    }));
    assert_eq!(f.delta_t(), 0.01);
}

#[test]
fn configuration_files_have_a_header_only() {
    let mut h = Header::new();
    h.set("FORMAT", "BINARY");
    h.set("FILE_TYPE", "CONFIGURATION");
    h.set("CHANNELS", "0");
    h.set("DELTA_T", "0.001");
    let f = read(h.to_bytes().unwrap());
    assert_eq!(f.len(), 0);
}

#[test]
fn sniffing() {
    let bytes = to_bytes(&[], &WriteOptions::default()).unwrap();
    assert!(Rpc3File::sniff(&bytes));
    assert!(!Rpc3File::sniff(b"MDF     4.10    "));
    assert!(!Rpc3File::sniff(b"FORMATX"));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn any_geometry_round_trips(
        len in 0usize..3000,
        channels in 1usize..5,
        ppf_exp in 1u32..9,
        fpg_exp in 0u32..3,
        float in any::<bool>(),
        big in any::<bool>(),
        samples_key in any::<bool>(),
        seed in any::<u64>(),
    ) {
        let ppf = 1usize << ppf_exp;
        let o = WriteOptions {
            data_type: if float { DataType::FloatingPoint } else { DataType::ShortInteger },
            byte_order: if big { ByteOrder::Big } else { ByteOrder::Little },
            pts_per_frame: ppf,
            pts_per_group: ppf << fpg_exp,
            samples_key,
            pad: Pad::LastValue,
            ..Default::default()
        };
        // Strictly increasing data never looks like padding.
        let data: Vec<Vec<f64>> = (0..channels)
            .map(|c| (0..len).map(|i| (i as f64 + 1.0) * (c as f64 + 1.0) + (seed % 7) as f64).collect())
            .collect();
        let chans: Vec<_> = data.iter().map(|d| ch("c", "u", d)).collect();
        let f = read(to_bytes(&chans, &o).unwrap());
        prop_assert_eq!(f.len(), len);
        for c in 0..channels {
            let got = f.read_all(c).unwrap();
            let scale = f.channels[c].scale;
            for (i, (&x, &y)) in data[c].iter().zip(&got).enumerate() {
                let want = if float { x as f32 } else { quantised(x, scale) };
                prop_assert_eq!(y, want, "channel {} sample {}", c, i);
            }
        }
    }

    /// Corrupt bytes anywhere: opening and reading may fail, never panic.
    #[test]
    fn corruption_never_panics(pos in any::<prop::sample::Index>(), byte in any::<u8>(), cut in any::<prop::sample::Index>()) {
        let a: Vec<f64> = (0..300).map(|i| i as f64).collect();
        let o = WriteOptions { pts_per_frame: 64, pts_per_group: 128, ..Default::default() };
        let mut bytes = to_bytes(&[ch("a", "", &a), ch("b", "", &a)], &o).unwrap();
        let i = pos.index(bytes.len());
        bytes[i] = byte;
        for b in [bytes.clone(), bytes[..cut.index(bytes.len())].to_vec()] {
            if let Ok(f) = Rpc3File::from_bytes(b, ReadOptions::default()) {
                for c in 0..f.channels.len() {
                    let _ = f.read_all(c);
                }
            }
        }
    }

    /// Header text that is mangled record by record.
    #[test]
    fn mangled_header_values_never_panic(key in 0usize..30, value in "\\PC{0,20}") {
        let a: Vec<f64> = (0..100).map(|i| i as f64).collect();
        let bytes = to_bytes(&[ch("a", "", &a)], &WriteOptions::default()).unwrap();
        let (h, size) = Header::parse(&bytes).unwrap();
        let mut h2 = h.clone();
        if let Some((k, _)) = h.params().get(key % h.len()) {
            h2.set(k, value.chars().filter(|c| (*c as u32) < 256).collect::<String>());
        }
        if let Ok(mut out) = h2.to_bytes() {
            out.extend_from_slice(&bytes[size..]);
            if let Ok(f) = Rpc3File::from_bytes(out, ReadOptions::default()) {
                for c in 0..f.channels.len() { let _ = f.read_all(c); }
            }
        }
    }
}
