//! Every way of storing data that the standard allows, written with the crate's test writer
//! and read back: bit positions and byte orders, all data types, unsorted groups, data lists
//! split mid-record, compression, VLSD/MLSD, column storage, conversions, compositions,
//! arrays, metadata, MDF 3 variants.

use mdf::writer::v3::{Cc3, Channel3, DataGroup3, File3, Group3};
use mdf::writer::*;
use mdf::{Mdf, Phys, Values};
use proptest::prelude::*;

fn open(spec: &FileSpec) -> Mdf {
    let m = Mdf::from_bytes(write(spec)).unwrap();
    assert!(m.warnings().is_empty() || spec.unfinalized.is_some(), "{:?}", m.warnings());
    // Every channel reads as the type it announces.
    for (g, grp) in m.groups().iter().enumerate() {
        if grp.is_vlsd() {
            continue;
        }
        for (c, ch) in grp.channels.iter().enumerate() {
            let s = m.read(g, c, None).unwrap_or_else(|e| panic!("{}: {e}", ch.name));
            assert_eq!(ch.value_type(), Some(s.values.value_type()), "{}", ch.name);
        }
    }
    m
}

fn ints(v: &Values) -> Vec<i128> {
    match v {
        Values::U8(x) => x.iter().map(|&a| a as i128).collect(),
        Values::U16(x) => x.iter().map(|&a| a as i128).collect(),
        Values::U32(x) => x.iter().map(|&a| a as i128).collect(),
        Values::U64(x) => x.iter().map(|&a| a as i128).collect(),
        Values::I8(x) => x.iter().map(|&a| a as i128).collect(),
        Values::I16(x) => x.iter().map(|&a| a as i128).collect(),
        Values::I32(x) => x.iter().map(|&a| a as i128).collect(),
        Values::I64(x) => x.iter().map(|&a| a as i128).collect(),
        other => panic!("not integers: {other:?}"),
    }
}

fn float_bits(v: &Values) -> Vec<u64> {
    match v {
        Values::F32(x) => x.iter().map(|a| a.to_bits() as u64).collect(),
        Values::F64(x) => x.iter().map(|a| a.to_bits()).collect(),
        other => panic!("not floats: {other:?}"),
    }
}

fn sext(v: u64, bits: u32) -> i64 {
    if bits >= 64 {
        v as i64
    } else {
        ((v << (64 - bits)) as i64) >> (64 - bits)
    }
}

fn mask(bits: u32) -> u64 {
    if bits >= 64 {
        u64::MAX
    } else {
        (1 << bits) - 1
    }
}

/// A tiny deterministic generator for test values.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn group(channels: Vec<ChannelSpec>, data_bytes: u32, records: Vec<Vec<u8>>) -> GroupSpec {
    GroupSpec { name: "g".into(), data_bytes, channels, records, ..Default::default() }
}

#[test]
fn integers_at_every_bit_position_and_order() {
    // One channel per (width, bit offset, order, sign), each in its own bytes; every other bit
    // of the record is set so that masking mistakes show.
    let mut chans = Vec::new();
    let mut layout = Vec::new();
    let mut pos = 0u32;
    for bits in 1..=64u32 {
        for off in 0..8u32 {
            for be in [false, true] {
                for signed in [false, true] {
                    let dt = match (signed, be) {
                        (false, false) => 0,
                        (false, true) => 1,
                        (true, false) => 2,
                        (true, true) => 3,
                    };
                    let mut c =
                        ChannelSpec::new(&format!("i{bits}_{off}_{be}_{signed}"), dt, pos, bits);
                    c.bit_offset = off as u8;
                    chans.push(c);
                    layout.push((pos, off, bits, be, signed));
                    pos += (off + bits).div_ceil(8);
                }
            }
        }
    }
    let size = pos as usize;
    let patterns = |bits: u32| {
        [
            0u64,
            mask(bits),
            1,
            1 << (bits - 1),
            0x5555_5555_5555_5555 & mask(bits),
            0xDEAD_BEEF_F00D_CAFE & mask(bits),
        ]
    };
    let mut records = Vec::new();
    for k in 0..6 {
        let mut r = vec![0xFFu8; size];
        for &(p, off, bits, be, _) in &layout {
            put_bits(&mut r, p as usize, off, bits, be, patterns(bits)[k]);
        }
        records.push(r);
    }
    let spec = FileSpec {
        data_groups: vec![DataGroupSpec::sorted(group(chans, size as u32, records))],
        ..Default::default()
    };
    let mdf = open(&spec);
    let all: Vec<usize> = (0..layout.len()).collect();
    for (c, r) in mdf.read_many(0, &all, None).into_iter().enumerate() {
        let (_, _, bits, _, signed) = layout[c];
        let got = ints(&r.unwrap().values);
        let want: Vec<i128> = patterns(bits)
            .iter()
            .map(|&v| if signed { sext(v, bits) as i128 } else { v as i128 })
            .collect();
        assert_eq!(got, want, "{}", mdf.groups()[0].channels[c].name);
    }
}

#[test]
fn floats_and_complex_numbers() {
    let halves: [(u16, f32); 6] = [
        (0x3C00, 1.0),
        (0xC000, -2.0),
        (0x7BFF, 65504.0),
        (0x0001, 5.960_464_5e-8),
        (0x7C00, f32::INFINITY),
        (0x8000, -0.0),
    ];
    let f32s = [0.0f32, -0.0, 1.5, f32::MIN_POSITIVE / 4.0, f32::INFINITY, f32::NAN];
    let f64s = [0.0f64, -1e300, 2.5e-310, f64::NEG_INFINITY, f64::NAN, std::f64::consts::PI];
    let mut chans = Vec::new();
    let mut p = 0;
    let mut add = |name: &str, dt: u8, bits: u32, chans: &mut Vec<ChannelSpec>| {
        chans.push(ChannelSpec::new(name, dt, p, bits));
        p += bits / 8;
        p - bits / 8
    };
    let h_le = add("h_le", 4, 16, &mut chans);
    let h_be = add("h_be", 5, 16, &mut chans);
    let s_le = add("s_le", 4, 32, &mut chans);
    let s_be = add("s_be", 5, 32, &mut chans);
    let d_le = add("d_le", 4, 64, &mut chans);
    let d_be = add("d_be", 5, 64, &mut chans);
    let c_le = add("c_le", 15, 128, &mut chans);
    let c_be = add("c_be", 16, 64, &mut chans);
    let size = p as usize;
    let mut records = Vec::new();
    for k in 0..6 {
        let mut r = vec![0u8; size];
        put_bits(&mut r, h_le as usize, 0, 16, false, halves[k].0 as u64);
        put_bits(&mut r, h_be as usize, 0, 16, true, halves[k].0 as u64);
        put_bits(&mut r, s_le as usize, 0, 32, false, f32s[k].to_bits() as u64);
        put_bits(&mut r, s_be as usize, 0, 32, true, f32s[k].to_bits() as u64);
        put_bits(&mut r, d_le as usize, 0, 64, false, f64s[k].to_bits());
        put_bits(&mut r, d_be as usize, 0, 64, true, f64s[k].to_bits());
        put_bits(&mut r, c_le as usize, 0, 64, false, f64s[k].to_bits());
        put_bits(&mut r, c_le as usize + 8, 0, 64, false, (k as f64).to_bits());
        put_bits(&mut r, c_be as usize, 0, 32, true, f32s[k].to_bits() as u64);
        put_bits(&mut r, c_be as usize + 4, 0, 32, true, (-(k as f32)).to_bits() as u64);
        records.push(r);
    }
    let spec = FileSpec {
        data_groups: vec![DataGroupSpec::sorted(group(chans, size as u32, records))],
        ..Default::default()
    };
    let mdf = open(&spec);
    let r = |c| mdf.read(0, c, None).unwrap().values;
    let want_h: Vec<u64> = halves.iter().map(|h| h.1.to_bits() as u64).collect();
    assert_eq!(float_bits(&r(0)), want_h);
    assert_eq!(float_bits(&r(1)), want_h);
    let want_s: Vec<u64> = f32s.iter().map(|f| f.to_bits() as u64).collect();
    assert_eq!(float_bits(&r(2)), want_s);
    assert_eq!(float_bits(&r(3)), want_s);
    let want_d: Vec<u64> = f64s.iter().map(|f| f.to_bits()).collect();
    assert_eq!(float_bits(&r(4)), want_d);
    assert_eq!(float_bits(&r(5)), want_d);
    let Values::C64(c) = r(6) else { panic!() };
    assert_eq!(
        c.iter().map(|z| (z[0].to_bits(), z[1])).collect::<Vec<_>>(),
        f64s.iter().enumerate().map(|(k, f)| (f.to_bits(), k as f64)).collect::<Vec<_>>()
    );
    let Values::C32(c) = r(7) else { panic!() };
    assert_eq!(
        c.iter().map(|z| (z[0].to_bits(), z[1])).collect::<Vec<_>>(),
        f32s.iter().enumerate().map(|(k, f)| (f.to_bits(), -(k as f32))).collect::<Vec<_>>()
    );
}

#[test]
fn fixed_length_text_and_bytes() {
    let texts = ["", "a", "°é", "ä€x", "Ω€", "long text!!"];
    type Encoder = fn(&str) -> Vec<u8>;
    let encs: [(u8, Encoder); 4] = [
        (6, |s| s.chars().map(|c| c as u32 as u8).collect()),
        (7, |s| s.as_bytes().to_vec()),
        (8, |s| s.encode_utf16().flat_map(u16::to_le_bytes).collect()),
        (9, |s| s.encode_utf16().flat_map(u16::to_be_bytes).collect()),
    ];
    let width = 24u32;
    let mut chans = Vec::new();
    for (i, (dt, _)) in encs.iter().enumerate() {
        chans.push(ChannelSpec::new(&format!("t{dt}"), *dt, i as u32 * width, width * 8));
    }
    chans.push(ChannelSpec::new("bytes", 10, 4 * width, 5 * 8));
    let size = (4 * width + 5) as usize;
    let mut records = Vec::new();
    for (k, t) in texts.iter().enumerate() {
        let mut r = vec![0u8; size];
        for (i, (_, enc)) in encs.iter().enumerate() {
            let b = enc(t);
            r[i * width as usize..i * width as usize + b.len()].copy_from_slice(&b);
        }
        r[4 * width as usize..].copy_from_slice(&[k as u8, 0, 255, 0, k as u8]);
        records.push(r);
    }
    let spec = FileSpec {
        data_groups: vec![DataGroupSpec::sorted(group(chans, size as u32, records))],
        ..Default::default()
    };
    let mdf = open(&spec);
    for c in 0..4 {
        let v = mdf.read(0, c, None).unwrap().values;
        let Values::Text(t) = v else { panic!("{v:?}") };
        if c == 0 {
            // Latin-1 has no € or Ω: what was written is their low bytes.
            let latin: Vec<String> =
                texts.iter().map(|s| encs[0].1(s).iter().map(|&b| b as char).collect()).collect();
            assert_eq!(t, latin);
        } else {
            assert_eq!(t, texts, "channel {c}");
        }
    }
    let v = mdf.read(0, 4, None).unwrap().values;
    for k in 0..texts.len() {
        assert_eq!(v.bytes_at(k).unwrap(), &[k as u8, 0, 255, 0, k as u8]);
    }
}

fn vlsd_values() -> Vec<Vec<u8>> {
    (0..40).map(|i| "αβγ".repeat(i % 5).bytes().chain(format!("#{i}").bytes()).collect()).collect()
}

#[test]
fn vlsd_in_signal_data_lists() {
    let values = vlsd_values();
    for (block_size, zip) in [(0, false), (0, true), (7, false), (13, true), (1, false)] {
        let mut offsets = Vec::new();
        let mut off = 0u64;
        for v in &values {
            offsets.push(off);
            off += 4 + v.len() as u64;
        }
        let mut ch = ChannelSpec::new("text", 7, 0, 64);
        ch.kind = 1;
        ch.signal = Signal::SignalData { values: values.clone(), block_size, zip };
        let records = offsets.iter().map(|o| o.to_le_bytes().to_vec()).collect();
        let spec = FileSpec {
            data_groups: vec![DataGroupSpec::sorted(group(vec![ch], 8, records))],
            ..Default::default()
        };
        let mdf = open(&spec);
        let Values::Text(t) = mdf.read(0, 0, None).unwrap().values else { panic!() };
        let want: Vec<String> =
            values.iter().map(|v| String::from_utf8(v.clone()).unwrap()).collect();
        assert_eq!(t, want, "block size {block_size}, zip {zip}");
        // A range reads the same values.
        let Values::Text(part) = mdf.read(0, 0, Some(5..17)).unwrap().values else { panic!() };
        assert_eq!(part, want[5..17]);
    }
}

#[test]
fn vlsd_channel_groups_and_max_length_data() {
    let values = vlsd_values();
    let mut offsets = Vec::new();
    let mut off = 0u64;
    for v in &values {
        offsets.push(off);
        off += 4 + v.len() as u64;
    }
    // Group 0: f64 time, VLSD offset (bytes), MLSD bytes (max 6) and its length.
    let mut vl = ChannelSpec::new("blob", 10, 8, 64);
    vl.kind = 1;
    vl.signal = Signal::VlsdGroup(1);
    let mut ml = ChannelSpec::new("short", 7, 16, 6 * 8);
    ml.kind = 5;
    ml.signal = Signal::MaxLength(3);
    let len = ChannelSpec::new("short_len", 0, 22, 8);
    let records: Vec<Vec<u8>> = (0..values.len())
        .map(|k| {
            let mut r = vec![0u8; 23];
            r[..8].copy_from_slice(&(k as f64 * 0.5).to_le_bytes());
            r[8..16].copy_from_slice(&offsets[k].to_le_bytes());
            let s = format!("s{k}xyz");
            r[16..16 + s.len().min(6)].copy_from_slice(&s.as_bytes()[..s.len().min(6)]);
            r[22] = (k % 7) as u8;
            r
        })
        .collect();
    let fixed =
        GroupSpec { record_id: 1, ..group(vec![ChannelSpec::time(0), vl, ml, len], 23, records) };
    let vlsd =
        GroupSpec { record_id: 2, vlsd: true, records: values.clone(), ..Default::default() };
    for id_size in [1, 2, 4, 8] {
        for layout in [
            DataLayout::Single,
            DataLayout::List {
                block_size: 9,
                zip: Some(Zip::Deflate),
                per_list: 2,
                header_list: true,
            },
        ] {
            let dg = DataGroupSpec {
                rec_id_size: id_size,
                groups: vec![fixed.clone(), vlsd.clone()],
                layout: layout.clone(),
            };
            let mdf = open(&FileSpec { data_groups: vec![dg], ..Default::default() });
            assert!(mdf.groups()[1].is_vlsd());
            let v = mdf.read(0, 1, None).unwrap().values;
            for (k, want) in values.iter().enumerate() {
                assert_eq!(
                    v.bytes_at(k).unwrap(),
                    want.as_slice(),
                    "id {id_size} {layout:?} blob {k}"
                );
            }
            let Values::Text(short) = mdf.read(0, 2, None).unwrap().values else { panic!() };
            for (k, s) in short.iter().enumerate() {
                let full = format!("s{k}xyz");
                let full = &full[..full.len().min(6)];
                assert_eq!(s, &full[..(k % 7).min(full.len())], "MLSD {k}");
            }
            assert_eq!(mdf.master_of(0), Some((0, 0)));
            assert!(mdf.read(1, 0, None).is_err(), "a VLSD group has no samples");
        }
    }
}

#[test]
fn invalidation_bits_and_column_storage() {
    let n = 50;
    let records: Vec<Vec<u8>> = (0..n)
        .map(|k| {
            let mut r = vec![0u8; 6];
            r[..4].copy_from_slice(&(k as f32).to_le_bytes());
            r[4] = k as u8;
            // Invalidation byte: bit 3 for the float, bit 0 for the byte.
            r[5] = ((k % 3 == 0) as u8) << 3 | (k % 5 == 0) as u8;
            r
        })
        .collect();
    let chans = vec![
        ChannelSpec::new("f", 4, 0, 32).invalid_bit(3),
        ChannelSpec::new("b", 0, 4, 8).invalid_bit(0),
        {
            let mut c = ChannelSpec::new("never", 0, 4, 8);
            c.flags = 1;
            c
        },
    ];
    let g = GroupSpec { inval_bytes: 1, ..group(chans, 5, records) };
    for (version, layout) in [
        (410, DataLayout::Single),
        (420, DataLayout::Column { per_block: 7 }),
        (420, DataLayout::Column { per_block: 100 }),
    ] {
        let dg = DataGroupSpec { rec_id_size: 0, groups: vec![g.clone()], layout: layout.clone() };
        let mdf = open(&FileSpec { version, data_groups: vec![dg], ..Default::default() });
        let s = mdf.read(0, 0, None).unwrap();
        assert_eq!(
            s.values.to_f64().unwrap(),
            (0..n).map(|k| k as f64).collect::<Vec<_>>(),
            "{layout:?}"
        );
        assert_eq!(
            (0..n).filter(|&k| !s.is_valid(k)).collect::<Vec<_>>(),
            (0..n).filter(|k| k % 3 == 0).collect::<Vec<_>>()
        );
        let s = mdf.read(0, 1, Some(10..30)).unwrap();
        assert_eq!(
            (0..20).filter(|&k| !s.is_valid(k)).map(|k| k + 10).collect::<Vec<_>>(),
            (10..30).filter(|k| k % 5 == 0).collect::<Vec<_>>()
        );
        let s = mdf.read(0, 2, None).unwrap();
        assert!((0..n).all(|k| !s.is_valid(k)), "all-invalid flag");
    }
}

#[test]
fn unfinalised_files_are_recounted() {
    let records: Vec<Vec<u8>> = (0..30u8).map(|k| vec![k, 0]).collect();
    let mut g = group(vec![ChannelSpec::new("u", 0, 0, 16)], 2, records);
    g.cycles = Some(0);
    let spec = FileSpec {
        unfinalized: Some(1),
        data_groups: vec![DataGroupSpec::sorted(g)],
        ..Default::default()
    };
    let mdf = open(&spec);
    assert!(mdf.unfinalized().is_some());
    assert_eq!(mdf.groups()[0].cycles, 30);
    assert_eq!(ints(&mdf.read(0, 0, None).unwrap().values), (0..30).collect::<Vec<i128>>());
    assert!(mdf.warnings().iter().any(|w| w.contains("not finalised")));
}

fn phys(mdf: &Mdf, g: usize, c: usize) -> Vec<Phys> {
    let s = mdf.read(g, c, None).unwrap();
    Mdf::physical(&mdf.groups()[g].channels[c], &s)
}

fn txt(s: &str) -> CcRef {
    CcRef::Text(s.into())
}

#[test]
fn every_conversion() {
    let raw: Vec<i16> = (-3..12).collect();
    let floats: Vec<f64> = raw.iter().map(|&x| x as f64 * 0.5).collect();
    let convs: Vec<(&str, Cc)> = vec![
        ("linear", Cc::WithUnit("km/h".into(), Box::new(Cc::Linear { a: 2.0, b: 1.0 }))),
        ("rational", Cc::Rational([0.0, 1.0, 0.0, 0.0, 0.0, 2.0])),
        ("formula", Cc::Formula("X^2 - 1".into())),
        ("tab_interp", Cc::TableInterp(vec![(0.0, 0.0), (10.0, 100.0)])),
        ("tab", Cc::Table(vec![(0.0, 0.0), (10.0, 100.0)])),
        ("range_value", Cc::RangeToValue(vec![(0.0, 3.0, 1.0), (4.0, 7.0, 2.0)], -9.0)),
        (
            "value_text",
            Cc::ValueToText(
                vec![
                    (0.0, txt("zero")),
                    (1.0, txt("")),
                    (2.0, CcRef::Nil),
                    (3.0, CcRef::Conv(Box::new(Cc::Linear { a: 100.0, b: 0.0 }))),
                ],
                CcRef::Conv(Box::new(Cc::Linear { a: -1.0, b: 0.0 })),
            ),
        ),
        (
            "range_text",
            Cc::RangeToText(vec![(0.0, 4.0, txt("low")), (5.0, 9.0, txt("high"))], txt("other")),
        ),
        ("range_text_nil", Cc::RangeToText(vec![(0.0, 4.0, txt("low"))], CcRef::Nil)),
        (
            "bitfield",
            Cc::Bitfield(vec![
                (0b1, None, Cc::ValueToText(vec![(1.0, txt("on"))], txt(""))),
                (
                    0b110,
                    Some("mode".into()),
                    Cc::ValueToText(vec![(2.0, txt("A")), (4.0, txt("B"))], txt("?")),
                ),
            ]),
        ),
    ];
    let mut chans: Vec<ChannelSpec> = convs
        .iter()
        .map(|(name, cc)| {
            let mut c = ChannelSpec::new(name, 2, 0, 16);
            c.conversion = Some(cc.clone());
            c
        })
        .collect();
    let mut fc = ChannelSpec::new("float_ranges", 4, 2, 64);
    fc.conversion = Some(Cc::RangeToValue(vec![(0.0, 3.0, 1.0), (3.0, 7.0, 2.0)], -9.0));
    chans.push(fc);
    let mut tv = ChannelSpec::new("text_value", 7, 10, 32);
    tv.conversion = Some(Cc::TextToValue(vec![("on".into(), 1.0), ("off".into(), 0.0)], -1.0));
    chans.push(tv);
    let mut tt = ChannelSpec::new("text_text", 7, 10, 32);
    tt.conversion = Some(Cc::TextToText(
        vec![("on".into(), Some("AN".into())), ("off".into(), None)],
        Some("??".into()),
    ));
    chans.push(tt);
    let words = ["on", "off", "x"];
    let records = raw
        .iter()
        .enumerate()
        .map(|(k, &x)| {
            let mut r = vec![0u8; 14];
            r[..2].copy_from_slice(&x.to_le_bytes());
            r[2..10].copy_from_slice(&floats[k].to_le_bytes());
            let w = words[k % 3].as_bytes();
            r[10..10 + w.len()].copy_from_slice(w);
            r
        })
        .collect();
    let mdf = open(&FileSpec {
        data_groups: vec![DataGroupSpec::sorted(group(chans, 14, records))],
        ..Default::default()
    });
    let num = |v: Vec<f64>| v.into_iter().map(Phys::Num).collect::<Vec<_>>();
    let t = |s: &str| Phys::Text(s.into());
    let x: Vec<f64> = raw.iter().map(|&x| x as f64).collect();
    assert_eq!(mdf.groups()[0].channels[0].unit, "km/h", "unit from the conversion");
    assert_eq!(phys(&mdf, 0, 0), num(x.iter().map(|x| 2.0 * x + 1.0).collect()));
    assert_eq!(phys(&mdf, 0, 1), num(x.iter().map(|x| x / 2.0).collect()));
    assert_eq!(phys(&mdf, 0, 2), num(x.iter().map(|x| x * x - 1.0).collect()));
    assert_eq!(phys(&mdf, 0, 3), num(x.iter().map(|x| (x * 10.0).clamp(0.0, 100.0)).collect()));
    assert_eq!(
        phys(&mdf, 0, 4),
        num(x.iter().map(|&x| if x <= 5.0 { 0.0 } else { 100.0 }).collect())
    );
    assert_eq!(
        phys(&mdf, 0, 5),
        num(x
            .iter()
            .map(|&x| if (0.0..=3.0).contains(&x) {
                1.0
            } else if (4.0..=7.0).contains(&x) {
                2.0
            } else {
                -9.0
            })
            .collect())
    );
    let vt: Vec<Phys> = x
        .iter()
        .map(|&x| match x as i32 {
            0 => t("zero"),
            // A nil entry is empty text (as asammdf reads it); a nil default keeps the value.
            1 | 2 => t(""),
            3 => Phys::Num(300.0),
            _ => Phys::Num(-x),
        })
        .collect();
    assert_eq!(phys(&mdf, 0, 6), vt);
    let rt: Vec<Phys> = x
        .iter()
        .map(|&x| {
            t(if (0.0..=4.0).contains(&x) {
                "low"
            } else if (5.0..=9.0).contains(&x) {
                "high"
            } else {
                "other"
            })
        })
        .collect();
    assert_eq!(phys(&mdf, 0, 7), rt);
    let rtn: Vec<Phys> =
        x.iter().map(|&x| if (0.0..=4.0).contains(&x) { t("low") } else { Phys::Num(x) }).collect();
    assert_eq!(phys(&mdf, 0, 8), rtn);
    let bf: Vec<Phys> = raw
        .iter()
        .map(|&x| {
            if x < 0 {
                return t("");
            }
            let on = if x & 1 == 1 { "on|" } else { "" };
            let mode = match x & 0b110 {
                2 => "A",
                4 => "B",
                _ => "?",
            };
            t(&format!("{on}mode={mode}"))
        })
        .collect();
    assert_eq!(phys(&mdf, 0, 9), bf);
    // Floating-point input: ranges exclude their upper bound.
    let fr: Vec<Phys> = floats
        .iter()
        .map(|&x| {
            Phys::Num(if (0.0..3.0).contains(&x) {
                1.0
            } else if (3.0..7.0).contains(&x) {
                2.0
            } else {
                -9.0
            })
        })
        .collect();
    assert_eq!(phys(&mdf, 0, 10), fr);
    let tv: Vec<Phys> = (0..raw.len()).map(|k| Phys::Num([1.0, 0.0, -1.0][k % 3])).collect();
    assert_eq!(phys(&mdf, 0, 11), tv);
    let tt: Vec<Phys> = (0..raw.len()).map(|k| t(["AN", "off", "??"][k % 3])).collect();
    assert_eq!(phys(&mdf, 0, 12), tt);
    let vt = mdf.groups()[0].channels[6].conversion.as_ref().unwrap().value_table().unwrap();
    assert_eq!(
        vt.entries,
        vec![(0.0, 0.0, "zero".to_string()), (1.0, 1.0, String::new()), (2.0, 2.0, String::new())]
    );
}

#[test]
fn structures_and_arrays() {
    // A structure {a: u8, b: i16 BE} and a 2×3 array of u16, row- and column-major, with
    // invalidation bits per element.
    let n = 12u32;
    let mut st = ChannelSpec::new("st", 10, 0, 24);
    st.members = vec![ChannelSpec::new("st.a", 0, 0, 8), ChannelSpec::new("st.b", 3, 1, 16)];
    let mut row = ChannelSpec::new("row", 0, 3, 16).invalid_bit(0);
    row.array = Some(ArraySpec {
        dims: vec![2, 3],
        byte_offset_base: 2,
        inval_bit_base: 1,
        inverse: false,
    });
    let mut col = ChannelSpec::new("col", 0, 15, 16);
    col.array =
        Some(ArraySpec { dims: vec![2, 3], byte_offset_base: 2, inval_bit_base: 0, inverse: true });
    let size = 27;
    let records = (0..n)
        .map(|k| {
            let mut r = vec![0u8; size + 1];
            r[0] = k as u8;
            r[1..3].copy_from_slice(&(-(k as i16)).to_be_bytes());
            for e in 0..6u32 {
                r[3 + 2 * e as usize..5 + 2 * e as usize]
                    .copy_from_slice(&((100 * k + e) as u16).to_le_bytes());
                r[15 + 2 * e as usize..17 + 2 * e as usize]
                    .copy_from_slice(&((1000 * k + e) as u16).to_le_bytes());
            }
            r[size] = (1 << (k % 6)) as u8;
            r
        })
        .collect();
    let g = GroupSpec { inval_bytes: 1, ..group(vec![st, row, col], size as u32, records) };
    let mdf = open(&FileSpec { data_groups: vec![DataGroupSpec::sorted(g)], ..Default::default() });
    let grp = &mdf.groups()[0];
    let names: Vec<&str> = grp.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "st",
            "st.a",
            "st.b",
            "row",
            "row[0][0]",
            "row[0][1]",
            "row[0][2]",
            "row[1][0]",
            "row[1][1]",
            "row[1][2]",
            "col",
            "col[0][0]",
            "col[0][1]",
            "col[0][2]",
            "col[1][0]",
            "col[1][1]",
            "col[1][2]"
        ]
    );
    assert_eq!(grp.channels[0].children, vec![1, 2]);
    assert_eq!(ints(&mdf.read(0, 1, None).unwrap().values), (0..n as i128).collect::<Vec<_>>());
    assert_eq!(
        ints(&mdf.read(0, 2, None).unwrap().values),
        (0..n as i128).map(|k| -k).collect::<Vec<_>>()
    );
    let whole = mdf.read(0, 0, None).unwrap();
    assert_eq!(whole.values.bytes_at(3).unwrap(), &[3, 0xFF, 0xFD]);
    for (i, j) in [(0u32, 0u32), (0, 2), (1, 0), (1, 2)] {
        let row_el = 4 + (i * 3 + j) as usize;
        let s = mdf.read(0, row_el, None).unwrap();
        let e = i * 3 + j;
        assert_eq!(
            ints(&s.values),
            (0..n).map(|k| (100 * k + e) as i128).collect::<Vec<_>>(),
            "row[{i}][{j}]"
        );
        assert_eq!(
            (0..n as usize).filter(|&k| !s.is_valid(k)).collect::<Vec<_>>(),
            (0..n as usize).filter(|k| k % 6 == e as usize).collect::<Vec<_>>()
        );
        // Column-major: element [i][j] is stored at position j·2 + i.
        let col_el = 11 + (i * 3 + j) as usize;
        let e = j * 2 + i;
        assert_eq!(
            ints(&mdf.read(0, col_el, None).unwrap().values),
            (0..n).map(|k| (1000 * k + e) as i128).collect::<Vec<_>>(),
            "col[{i}][{j}]"
        );
    }
    assert_eq!(
        mdf.read(0, 3, None).unwrap().values.bytes_at(0).unwrap().len(),
        12,
        "the whole array as bytes"
    );
}

#[test]
fn metadata_attachments_and_events() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mdf_meta");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ext.dbc"), b"VERSION \"\"").unwrap();
    let comment = r#"<HDcomment xmlns="http://www.asam.net/mdf/v4"><TX>Test drive &amp; more</TX><common_properties><e name="author">Jo</e><e name="project">P1</e><tree name="vehicle"><e name="vin">WVW123</e><e name="mass" unit="kg">1500</e></tree></common_properties></HDcomment>"#;
    let mut ch = ChannelSpec::new("speed", 0, 0, 8);
    ch.unit = "km/h".into();
    ch.comment = "vehicle speed".into();
    ch.source = Some(SourceSpec { name: "ECU1".into(), path: "CAN1".into(), kind: 1, bus: 2 });
    let mut g = group(vec![ch], 1, vec![vec![1], vec![2]]);
    g.name = "Engine".into();
    g.comment = "<CGcomment><TX>100 ms raster</TX></CGcomment>".into();
    g.source = Some(SourceSpec { name: "Logger".into(), path: "".into(), kind: 4, bus: 0 });
    let spec = FileSpec {
        comment: Some(comment.into()),
        tz_offset_min: Some(60),
        data_groups: vec![DataGroupSpec::sorted(g)],
        attachments: vec![
            AttachmentSpec {
                file_name: "plain.txt".into(),
                mime: "text/plain".into(),
                data: Some(b"hello".to_vec()),
                compress: false,
            },
            AttachmentSpec {
                file_name: "zipped.dbc".into(),
                mime: "application/x-dbc".into(),
                data: Some(b"BO_ 1 X: 8 Y".repeat(50)),
                compress: true,
            },
            AttachmentSpec {
                file_name: "ext.dbc".into(),
                mime: "".into(),
                data: None,
                compress: false,
            },
        ],
        events: vec![
            EventSpec {
                name: "start".into(),
                kind: 1,
                sync: 1,
                base: 15,
                factor: 0.1,
                parent: None,
            },
            EventSpec {
                name: "inner".into(),
                kind: 0,
                sync: 1,
                base: 3,
                factor: 1.0,
                parent: Some(0),
            },
        ],
        ..Default::default()
    };
    let path = dir.join("meta.mf4");
    std::fs::write(&path, write(&spec)).unwrap();
    let mdf = Mdf::open(&path).unwrap();
    let h = mdf.header();
    assert_eq!(h.start_time_ns, Some(1_700_000_000_000_000_000));
    assert_eq!(h.tz_offset_min, Some(60));
    assert_eq!(h.comment, "Test drive & more");
    let props: Vec<(&str, &str)> =
        h.properties.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(
        props,
        [
            ("author", "Jo"),
            ("project", "P1"),
            ("vehicle.vin", "WVW123"),
            ("vehicle.mass [kg]", "1500")
        ]
    );
    let g = &mdf.groups()[0];
    assert_eq!((g.name.as_str(), g.comment.as_str()), ("Engine", "100 ms raster"));
    assert_eq!(g.source.as_ref().unwrap().kind, mdf::SourceKind::Tool);
    let c = &g.channels[0];
    assert_eq!((c.unit.as_str(), c.comment.as_str()), ("km/h", "vehicle speed"));
    let s = c.source.as_ref().unwrap();
    assert_eq!(
        (s.name.as_str(), s.path.as_str(), s.kind, s.bus),
        ("ECU1", "CAN1", mdf::SourceKind::Ecu, mdf::BusType::Can)
    );
    assert_eq!(mdf.attachments().len(), 3);
    assert_eq!(mdf.attachment_data(0).unwrap(), b"hello");
    assert_eq!(mdf.attachment_data(1).unwrap(), b"BO_ 1 X: 8 Y".repeat(50));
    assert!(mdf.attachments()[1].compressed);
    assert_eq!(mdf.attachment_data(2).unwrap(), b"VERSION \"\"");
    let ev = mdf.events();
    assert_eq!(ev.len(), 2);
    assert_eq!((ev[0].name.as_str(), ev[0].value, ev[0].sync), ("start", 1.5, mdf::SyncKind::Time));
    assert_eq!(ev[1].parent, Some(0));
    assert_eq!(mdf.history().len(), 1);
    assert_eq!(mdf.history()[0].comment, "written by the mdf crate's test writer");
}

#[test]
fn mdf3_files() {
    // Big-endian file: the default byte order of plain integer and float types.
    let mut chans = vec![
        Channel3 { master: true, unit: "s".into(), ..Channel3::new("time", 3, 0, 64) },
        Channel3::new("u12", 0, 64 + 3, 12),
        Channel3::new("i7", 1, 80 + 1, 7),
        Channel3::new("f32", 2, 88, 32),
        Channel3::new("le16", 13, 120, 16),
        Channel3 {
            long_name: true,
            display_name: Some("Disp".into()),
            ..Channel3::new("a.very.long.channel.name.beyond.thirty.two", 9, 136, 8)
        },
        Channel3::new("text", 7, 144, 40),
    ];
    chans[1].conversion = Some(Cc3::Polynomial([2.0, 0.0, 0.0, 6.0, 0.0, 0.0]));
    chans[2].conversion =
        Some(Cc3::ValueToText(vec![(-1.0, "minus one".into()), (5.0, "five".into())]));
    chans[3].conversion = Some(Cc3::Exponential([1.0, 2.0, 0.0, 0.0, 0.0, 1.0, 0.0]));
    chans[4].conversion = Some(Cc3::RangeToText(
        "none".into(),
        vec![(0.0, 9.0, "small".into()), (10.0, 99.0, "big".into())],
    ));
    chans[4].can_source = Some((0x123, 2, "Msg".into(), "ECU".into()));
    chans[5].conversion = Some(Cc3::Formula("X1 / 2".into()));
    let n = 20;
    let records: Vec<Vec<u8>> = (0..n)
        .map(|k| {
            let mut r = vec![0u8; 23];
            put_bits(&mut r, 0, 0, 64, true, (k as f64 * 0.01).to_bits());
            put_bits(&mut r, 8, 3, 12, true, k * 100);
            put_bits(&mut r, 10, 1, 7, true, (k as i64 - 10) as u64);
            put_bits(&mut r, 11, 0, 32, true, (k as f32 * 0.25).to_bits() as u64);
            put_bits(&mut r, 15, 0, 16, false, k * 5);
            r[17] = k as u8;
            r[18..23].copy_from_slice(format!("t{k:<4}").as_bytes());
            r
        })
        .collect();
    let second = Group3 {
        record_id: 2,
        record_size: 2,
        channels: vec![Channel3::new("other", 0, 0, 16)],
        records: (0..7).map(|k| vec![0, k]).collect(),
        comment: "two".into(),
    };
    for record_ids in [0u16, 1, 2] {
        let mut groups = vec![Group3 {
            record_id: 1,
            record_size: 23,
            channels: chans.clone(),
            records: records.clone(),
            comment: "one".into(),
        }];
        if record_ids > 0 {
            groups.push(second.clone());
        }
        let spec = File3 {
            big_endian: true,
            timestamp: Some((1_700_003_600_000_000_000, 1)),
            data_groups: vec![DataGroup3 { record_ids, groups }],
            ..Default::default()
        };
        let mdf = Mdf::from_bytes(v3::write(&spec)).unwrap();
        assert!(mdf.warnings().is_empty(), "{:?}", mdf.warnings());
        assert_eq!(mdf.version().to_string(), "3.30");
        assert_eq!(
            mdf.header().start_time_ns,
            Some(1_700_000_000_000_000_000),
            "UTC from local time and offset"
        );
        let g = &mdf.groups()[0];
        assert_eq!(g.comment, "one");
        assert_eq!(g.master, Some(0));
        assert_eq!(g.channels[5].name, "a.very.long.channel.name.beyond.thirty.two");
        assert_eq!(g.channels[5].display_name.as_deref(), Some("Disp"));
        assert_eq!(g.channels[4].source.as_ref().unwrap().bus, mdf::BusType::Can);
        let p = |c| phys(&mdf, 0, c);
        assert_eq!(p(0), (0..n).map(|k| Phys::Num(k as f64 * 0.01)).collect::<Vec<_>>());
        assert_eq!(
            ints(&mdf.read(0, 1, None).unwrap().values),
            (0..n).map(|k| (k * 100) as i128).collect::<Vec<_>>()
        );
        assert_eq!(p(1), (0..n).map(|k| Phys::Num(k as f64 * 100.0 * 3.0)).collect::<Vec<_>>());
        let i7: Vec<Phys> = (0..n as i64)
            .map(|k| match k - 10 {
                -1 => Phys::Text("minus one".into()),
                5 => Phys::Text("five".into()),
                _ => Phys::Text(String::new()),
            })
            .collect();
        assert_eq!(p(2), i7);
        assert_eq!(
            ints(&mdf.read(0, 2, None).unwrap().values),
            (0..n as i128).map(|k| k - 10).collect::<Vec<_>>()
        );
        let e: Vec<Phys> =
            (0..n).map(|k| Phys::Num(((k as f32 * 0.25) as f64).exp() / 2.0)).collect();
        assert_eq!(p(3), e);
        let rt: Vec<Phys> = (0..n)
            .map(|k| {
                Phys::Text(
                    if k * 5 <= 9 {
                        "small"
                    } else if k * 5 <= 99 {
                        "big"
                    } else {
                        "none"
                    }
                    .into(),
                )
            })
            .collect();
        assert_eq!(p(4), rt);
        assert_eq!(p(5), (0..n).map(|k| Phys::Num(k as f64 / 2.0)).collect::<Vec<_>>());
        let Values::Text(t) = mdf.read(0, 6, None).unwrap().values else { panic!() };
        assert_eq!(t, (0..n).map(|k| format!("t{k:<4}")).collect::<Vec<_>>());
        if record_ids > 0 {
            // [0, k] read in the file's big-endian default order.
            assert_eq!(ints(&mdf.read(1, 0, None).unwrap().values), (0..7).collect::<Vec<_>>());
        }
    }
}

#[test]
fn mdf3_code_page_texts() {
    let ch = Channel3::new("t", 7, 0, 32);
    let rec = vec![0x80, b'a', 0xE4, 0];
    let spec = File3 {
        code_page: 1252,
        data_groups: vec![DataGroup3 {
            record_ids: 0,
            groups: vec![Group3 {
                record_id: 0,
                record_size: 4,
                channels: vec![ch],
                records: vec![rec],
                comment: String::new(),
            }],
        }],
        ..Default::default()
    };
    let mdf = Mdf::from_bytes(v3::write(&spec)).unwrap();
    let Values::Text(t) = mdf.read(0, 0, None).unwrap().values else { panic!() };
    assert_eq!(t, ["€aä"]);
    assert!(mdf.header().local_time, "no timestamp: date and time fields in local time");
    assert_eq!(mdf.header().start_time_ns, Some(1_700_000_000_000_000_000));
}

/// A random channel for the round-trip property.
#[derive(Clone, Debug)]
enum Kind {
    UInt { bits: u32, off: u32, be: bool },
    Int { bits: u32, off: u32, be: bool },
    F32 { be: bool },
    F64 { be: bool },
    Bytes(u32),
    Text(u32),
}

fn kind() -> impl Strategy<Value = Kind> {
    prop_oneof![
        (1u32..=64, 0u32..8, any::<bool>()).prop_map(|(bits, off, be)| Kind::UInt {
            bits,
            off,
            be
        }),
        (1u32..=64, 0u32..8, any::<bool>()).prop_map(|(bits, off, be)| Kind::Int { bits, off, be }),
        any::<bool>().prop_map(|be| Kind::F32 { be }),
        any::<bool>().prop_map(|be| Kind::F64 { be }),
        (1u32..12).prop_map(Kind::Bytes),
        (1u32..12).prop_map(Kind::Text),
    ]
}

fn layout() -> impl Strategy<Value = (u8, Option<u8>, usize, bool)> {
    // (block size, zip: None / 0 deflate / 1 transposed, per list, header list)
    (1u8..80, prop_oneof![Just(None), Just(Some(0u8)), Just(Some(1u8))], 0usize..4, any::<bool>())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

    #[test]
    fn any_layout_round_trips(
        kinds in proptest::collection::vec(kind(), 1..7),
        nrec in 0usize..40,
        seed in 1u64..u64::MAX,
        list in proptest::option::of(layout()),
        id_choice in 0usize..5,
        second in proptest::option::of(0usize..30),
    ) {
        let mut rng = Rng(seed);
        let mut chans = vec![ChannelSpec::time(0)];
        let mut pos = 8u32;
        for (i, k) in kinds.iter().enumerate() {
            let (dt, bits, off) = match *k {
                Kind::UInt { bits, off, be } => (be as u8, bits, off),
                Kind::Int { bits, off, be } => (2 + be as u8, bits, off),
                Kind::F32 { be } => (4 + be as u8, 32, 0),
                Kind::F64 { be } => (4 + be as u8, 64, 0),
                Kind::Bytes(n) => (10, n * 8, 0),
                Kind::Text(n) => (7, n * 8, 0),
            };
            let mut c = ChannelSpec::new(&format!("c{i}"), dt, pos, bits);
            c.bit_offset = off as u8;
            chans.push(c);
            pos += (off + bits).div_ceil(8) + (rng.next() % 2) as u32;
        }
        let size = pos as usize;
        let mut want: Vec<Vec<u128>> = vec![Vec::new(); kinds.len()];
        let mut records = Vec::new();
        for k in 0..nrec {
            let mut r: Vec<u8> = (0..size).map(|_| rng.next() as u8).collect();
            r[..8].copy_from_slice(&(k as f64).to_le_bytes());
            for (i, kd) in kinds.iter().enumerate() {
                let c = &chans[i + 1];
                let v = rng.next();
                match *kd {
                    Kind::UInt { bits, off, be } => {
                        put_bits(&mut r, c.byte_offset as usize, off, bits, be, v);
                        want[i].push((v & mask(bits)) as u128);
                    }
                    Kind::Int { bits, off, be } => {
                        put_bits(&mut r, c.byte_offset as usize, off, bits, be, v);
                        want[i].push(sext(v & mask(bits), bits) as i128 as u128);
                    }
                    Kind::F32 { be } => {
                        put_bits(&mut r, c.byte_offset as usize, 0, 32, be, v & 0xFFFF_FFFF);
                        want[i].push((v & 0xFFFF_FFFF) as u128);
                    }
                    Kind::F64 { be } => {
                        put_bits(&mut r, c.byte_offset as usize, 0, 64, be, v);
                        want[i].push(v as u128);
                    }
                    Kind::Bytes(n) => {
                        let b = &mut r[c.byte_offset as usize..(c.byte_offset + n) as usize];
                        want[i].push(b.iter().fold(0u128, |a, &x| a << 8 | x as u128));
                    }
                    Kind::Text(n) => {
                        let len = (v % (n as u64 + 1)) as usize;
                        let b = &mut r[c.byte_offset as usize..(c.byte_offset + n) as usize];
                        for (j, x) in b.iter_mut().enumerate() {
                            *x = if j < len { b'a' + (rng.next() % 26) as u8 } else { 0 };
                        }
                        want[i].push(b[..len].iter().fold(len as u128, |a, &x| a << 8 | x as u128));
                    }
                }
            }
            records.push(r);
        }
        let rec_id_size = [0u8, 1, 2, 4, 8][id_choice];
        let rec_id_size = if second.is_some() { rec_id_size.max(1) } else { rec_id_size };
        let stride = size as u32 + rec_id_size as u32;
        let layout = match list {
            None => DataLayout::Single,
            Some((bs, zip, per_list, header_list)) => DataLayout::List {
                block_size: bs as usize,
                zip: zip.map(|z| if z == 0 { Zip::Deflate } else { Zip::Transposed(stride) }),
                per_list,
                header_list,
            },
        };
        let mut groups = vec![GroupSpec { record_id: 1, ..group(chans.clone(), size as u32, records) }];
        if let Some(m) = second {
            groups.push(GroupSpec {
                record_id: 7,
                ..group(vec![ChannelSpec::new("other", 0, 0, 16)], 2, (0..m as u16).map(|k| k.to_le_bytes().to_vec()).collect())
            });
        }
        let spec = FileSpec { data_groups: vec![DataGroupSpec { rec_id_size, groups, layout }], ..Default::default() };
        let mdf = Mdf::from_bytes(write(&spec)).unwrap();
        prop_assert!(mdf.warnings().is_empty(), "{:?}", mdf.warnings());
        let all: Vec<usize> = (0..chans.len()).collect();
        let res = mdf.read_many(0, &all, None);
        let t = res[0].as_ref().unwrap().values.to_f64().unwrap();
        prop_assert_eq!(t, (0..nrec).map(|k| k as f64).collect::<Vec<_>>());
        for (i, kd) in kinds.iter().enumerate() {
            let v = &res[i + 1].as_ref().unwrap().values;
            let got: Vec<u128> = match kd {
                Kind::UInt { .. } | Kind::Int { .. } => ints(v).into_iter().map(|x| x as u128).collect(),
                Kind::F32 { .. } | Kind::F64 { .. } => float_bits(v).into_iter().map(|x| x as u128).collect(),
                Kind::Bytes(_) => (0..v.len()).map(|k| v.bytes_at(k).unwrap().iter().fold(0u128, |a, &x| a << 8 | x as u128)).collect(),
                Kind::Text(_) => (0..v.len()).map(|k| {
                    let s = v.text_at(k).unwrap();
                    s.bytes().fold(s.len() as u128, |a, x| a << 8 | x as u128)
                }).collect(),
            };
            prop_assert_eq!(&got, &want[i], "channel {} {:?}", i, kd);
            // Any range is the matching slice.
            if nrec > 0 {
                let a = (seed % nrec as u64) as usize;
                let b = a + ((seed >> 20) % (nrec - a) as u64) as usize;
                let part = mdf.read(0, i + 1, Some(a as u64..b as u64)).unwrap();
                prop_assert_eq!(part.len(), b - a);
            }
        }
        if let Some(m) = second {
            prop_assert_eq!(ints(&mdf.read(1, 0, None).unwrap().values), (0..m as i128).collect::<Vec<_>>());
        }
    }
}

#[test]
fn virtual_master_and_data_channels() {
    // A virtual time master: the record index through a linear conversion; a virtual data
    // channel next to it.
    let mut t = ChannelSpec::new("t", 0, 0, 0);
    t.kind = 3;
    t.sync = 1;
    t.unit = "s".into();
    t.conversion = Some(Cc::Linear { a: 0.25, b: 2.0 });
    let mut idx = ChannelSpec::new("index", 0, 0, 0);
    idx.kind = 6;
    let v = ChannelSpec::new("v", 0, 0, 8);
    let g = group(vec![t, idx, v], 1, (0..9u8).map(|k| vec![k * 3]).collect());
    let mdf = open(&FileSpec { data_groups: vec![DataGroupSpec::sorted(g)], ..Default::default() });
    let grp = &mdf.groups()[0];
    assert_eq!(grp.master, Some(0));
    assert_eq!(grp.channels[0].kind, mdf::ChannelKind::VirtualMaster);
    assert_eq!(mdf.master_of(0), Some((0, 0)));
    assert_eq!(
        phys(&mdf, 0, 0),
        (0..9).map(|k| Phys::Num(2.0 + 0.25 * k as f64)).collect::<Vec<_>>()
    );
    assert_eq!(ints(&mdf.read(0, 1, Some(3..6)).unwrap().values), vec![3, 4, 5]);
    assert_eq!(
        ints(&mdf.read(0, 2, None).unwrap().values),
        (0..9).map(|k| k * 3).collect::<Vec<_>>()
    );
}
