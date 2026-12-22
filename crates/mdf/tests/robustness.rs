//! Damaged files: truncated, with bytes overwritten, or random. Opening and reading them may
//! fail, but must never panic, hang or allocate without bound.

use std::path::Path;

use mdf::writer::v3::{Cc3, Channel3, DataGroup3, File3, Group3};
use mdf::writer::*;
use mdf::Mdf;
use proptest::prelude::*;

/// Open and read everything there is; errors are fine.
fn exercise(bytes: Vec<u8>) {
    let Ok(mdf) = Mdf::from_bytes(bytes) else { return };
    let _ = mdf.warnings();
    for g in 0..mdf.groups().len() {
        let n = mdf.groups()[g].channels.len();
        let all: Vec<usize> = (0..n).collect();
        for (c, r) in mdf.read_many(g, &all, None).into_iter().enumerate() {
            if let Ok(s) = r {
                let _ = Mdf::physical(&mdf.groups()[g].channels[c], &s);
            }
        }
        let _ = mdf.read_many(g, &all, Some(1..3));
        let _ = mdf.master_of(g);
    }
    for a in 0..mdf.attachments().len() {
        let _ = mdf.attachment_data(a);
    }
}

/// A file using most of what the writer can do.
fn rich_v4() -> Vec<u8> {
    let values: Vec<Vec<u8>> = (0..20).map(|i| format!("value {i}").into_bytes()).collect();
    let mut offs = Vec::new();
    let mut o = 0u64;
    for v in &values {
        offs.push(o);
        o += 4 + v.len() as u64;
    }
    let mut sd = ChannelSpec::new("sd", 7, 8, 64);
    sd.kind = 1;
    sd.signal = Signal::SignalData { values: values.clone(), block_size: 11, zip: true };
    let mut vg = ChannelSpec::new("vg", 10, 16, 64);
    vg.kind = 1;
    vg.signal = Signal::VlsdGroup(1);
    let mut conv = ChannelSpec::new("conv", 2, 24, 13).invalid_bit(2);
    conv.bit_offset = 3;
    conv.conversion = Some(Cc::ValueToText(
        vec![
            (1.0, CcRef::Text("one".into())),
            (2.0, CcRef::Conv(Box::new(Cc::Formula("X*2+sin(X)".into())))),
        ],
        CcRef::Conv(Box::new(Cc::RangeToText(
            vec![(0.0, 9.0, CcRef::Text("low".into()))],
            CcRef::Nil,
        ))),
    ));
    let mut arr = ChannelSpec::new("arr", 1, 27, 16);
    arr.array = Some(ArraySpec {
        dims: vec![2, 2],
        byte_offset_base: 2,
        inval_bit_base: 1,
        inverse: false,
    });
    let mut st = ChannelSpec::new("st", 10, 35, 16);
    st.members = vec![ChannelSpec::new("st.a", 0, 35, 8), ChannelSpec::new("st.b", 2, 36, 8)];
    let mut ml = ChannelSpec::new("ml", 7, 37, 32);
    ml.kind = 5;
    ml.signal = Signal::MaxLength(7);
    let len = ChannelSpec::new("len", 0, 41, 8);
    let records: Vec<Vec<u8>> = (0..20u64)
        .map(|k| {
            let mut r = vec![0u8; 43];
            r[..8].copy_from_slice(&(k as f64).to_le_bytes());
            r[8..16].copy_from_slice(&offs[k as usize].to_le_bytes());
            r[16..24].copy_from_slice(&offs[k as usize].to_le_bytes());
            put_bits(&mut r, 24, 3, 13, false, k);
            for e in 0..4 {
                r[27 + 2 * e] = k as u8;
            }
            r[35] = k as u8;
            r[37..41].copy_from_slice(b"abcd");
            r[41] = (k % 5) as u8;
            r[42] = k as u8;
            r
        })
        .collect();
    let fixed = GroupSpec {
        name: "fixed".into(),
        record_id: 1,
        data_bytes: 42,
        inval_bytes: 1,
        channels: vec![ChannelSpec::time(0), sd, vg, conv, arr, st, ml, len],
        records,
        ..Default::default()
    };
    let vlsd = GroupSpec { record_id: 2, vlsd: true, records: values, ..Default::default() };
    let spec = FileSpec {
        comment: Some("<HDcomment><TX>rich</TX><common_properties><e name=\"a\">b</e></common_properties></HDcomment>".into()),
        data_groups: vec![
            DataGroupSpec {
                rec_id_size: 2,
                groups: vec![fixed, vlsd],
                layout: DataLayout::List { block_size: 50, zip: Some(Zip::Transposed(45)), per_list: 2, header_list: true },
            },
            DataGroupSpec::sorted(GroupSpec {
                data_bytes: 2,
                channels: vec![ChannelSpec::new("u16", 1, 0, 16)],
                records: (0..30u16).map(|k| k.to_be_bytes().to_vec()).collect(),
                ..Default::default()
            }),
        ],
        attachments: vec![AttachmentSpec { file_name: "a.dbc".into(), mime: "".into(), data: Some(b"BO_".repeat(30)), compress: true }],
        events: vec![EventSpec { name: "e".into(), kind: 0, sync: 1, base: 1, factor: 1.0, parent: None }],
        ..Default::default()
    };
    write(&spec)
}

fn rich_v3() -> Vec<u8> {
    let mut a = Channel3::new("a", 0, 3, 12);
    a.conversion = Some(Cc3::RangeToText("d".into(), vec![(0.0, 5.0, "x".into())]));
    let mut b = Channel3::new("b", 2, 16, 32);
    b.conversion = Some(Cc3::Logarithmic([1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]));
    let g1 = Group3 {
        record_id: 1,
        record_size: 6,
        channels: vec![a, b],
        records: (0..10).map(|k| vec![k; 6]).collect(),
        comment: "c".into(),
    };
    let g2 = Group3 {
        record_id: 2,
        record_size: 1,
        channels: vec![Channel3::new("c", 7, 0, 8)],
        records: vec![vec![b'x']; 4],
        comment: String::new(),
    };
    v3::write(&File3 {
        big_endian: true,
        data_groups: vec![DataGroup3 { record_ids: 2, groups: vec![g1, g2] }],
        ..Default::default()
    })
}

fn damage(base: &[u8]) {
    let len = base.len();
    // Every truncation in the first kilobyte, then a few hundred spread over the rest.
    let mut cuts: Vec<usize> = (0..len.min(1024)).collect();
    cuts.extend((1024..len).step_by((len / 300).max(1)));
    for cut in cuts {
        exercise(base[..cut].to_vec());
    }
    // Overwrite bytes with values that upset lengths, counts and links.
    let step = (len / 1500).max(1);
    for pos in (0..len).step_by(step) {
        for v in [0x00, 0xFF, 0x7F, base[pos] ^ 0x01] {
            let mut b = base.to_vec();
            b[pos] = v;
            exercise(b);
        }
    }
}

#[test]
fn damaged_writer_files() {
    damage(&rich_v4());
    damage(&rich_v3());
}

#[test]
fn damaged_asammdf_files() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/mdf");
    for name in [
        "can_bus_logging.mf4",
        "v420_transposed.mf4",
        "v410_text_bytes.mf4",
        "v330_conversions_text.mdf",
    ] {
        let bytes = std::fs::read(dir.join(name)).unwrap();
        damage(&bytes[..bytes.len().min(200_000)]);
    }
}

#[test]
fn the_undamaged_files_read_cleanly() {
    for bytes in [rich_v4(), rich_v3()] {
        let mdf = Mdf::from_bytes(bytes).unwrap();
        assert!(mdf.warnings().is_empty(), "{:?}", mdf.warnings());
        for g in 0..mdf.groups().len() {
            if mdf.groups()[g].is_vlsd() {
                continue;
            }
            for c in 0..mdf.groups()[g].channels.len() {
                mdf.read(g, c, None).unwrap_or_else(|e| panic!("{g}/{c}: {e}"));
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, ..ProptestConfig::default() })]

    /// Random bytes behind a valid ID block, and random patches over a real file.
    #[test]
    fn random_bytes_never_panic(tail in proptest::collection::vec(any::<u8>(), 0..2000), v4 in any::<bool>()) {
        let mut b = if v4 { b"MDF     4.10    test    \0\0\0\0\x9a\x01".to_vec() } else { b"MDF     3.30    test    \0\0\0\0\x4a\x01".to_vec() };
        b.resize(64, 0);
        b.extend(tail);
        exercise(b);
    }

    #[test]
    fn random_patches_never_panic(patches in proptest::collection::vec((any::<prop::sample::Index>(), any::<u64>()), 1..8)) {
        let mut b = rich_v4();
        for (at, v) in patches {
            let i = at.index(b.len() - 8);
            b[i..i + 8].copy_from_slice(&v.to_le_bytes());
        }
        exercise(b);
    }
}

#[test]
fn metadata_nested_without_end_is_read_without_going_down_all_the_way() {
    let deep = format!("<CNcomment><TX>hello</TX>{}", "<a>".repeat(200_000));
    let (comment, _) = mdf::comment_and_properties(&deep);
    assert_eq!(comment, "hello");
    let closed = format!("{}{}", "<a>".repeat(200_000), "</a>".repeat(200_000));
    assert!(mdf::parse_xml(&closed).is_some());
}
