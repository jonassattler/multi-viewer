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

/// A file whose values are stored by columns, with a value of each length.
fn columns_v4() -> Vec<u8> {
    let mut text = ChannelSpec::new("text", 7, 8, 32);
    text.kind = 5;
    text.signal = Signal::MaxLength(2);
    let group = GroupSpec {
        data_bytes: 13,
        inval_bytes: 1,
        channels: vec![
            ChannelSpec::time(0),
            text.invalid_bit(1),
            ChannelSpec::new("len", 0, 12, 8),
        ],
        records: (0..20u8)
            .map(|k| [&(k as f64).to_le_bytes()[..], b"abcd", &[k % 5, 2 * (k % 2)]].concat())
            .collect(),
        ..Default::default()
    };
    let layout = DataLayout::Column { per_block: 7 };
    let data_groups = vec![DataGroupSpec { rec_id_size: 0, groups: vec![group], layout }];
    write(&FileSpec { version: 420, data_groups, ..Default::default() })
}

#[test]
fn damaged_writer_files() {
    damage(&rich_v4());
    damage(&columns_v4());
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
    for bytes in [rich_v4(), columns_v4(), rich_v3()] {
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

// --- files made to be wrong in one way ----------------------------------------------------------

/// Where the blocks of a kind are.
fn blocks(file: &[u8], id: &[u8; 4]) -> Vec<usize> {
    (0..file.len().saturating_sub(24)).step_by(8).filter(|&i| &file[i..i + 4] == id).collect()
}

fn put(file: &mut [u8], at: usize, value: u64) {
    file[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// Put another block at the end of a file. Where it is.
fn add_block(file: &mut Vec<u8>, id: &[u8; 4], links: &[u64], data: &[u8]) -> u64 {
    file.resize(file.len().next_multiple_of(8), 0);
    let at = file.len() as u64;
    file.extend_from_slice(id);
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&(24 + 8 * links.len() as u64 + data.len() as u64).to_le_bytes());
    file.extend_from_slice(&(links.len() as u64).to_le_bytes());
    links.iter().for_each(|link| file.extend_from_slice(&link.to_le_bytes()));
    file.extend_from_slice(data);
    at
}

/// A file of one group with three records.
fn one_group(channels: Vec<ChannelSpec>, record: &[u8]) -> Vec<u8> {
    let group = GroupSpec {
        data_bytes: record.len() as u32,
        channels,
        records: vec![record.to_vec(); 3],
        ..Default::default()
    };
    write(&FileSpec { data_groups: vec![DataGroupSpec::sorted(group)], ..Default::default() })
}

fn with_conversion(cc: Cc) -> ChannelSpec {
    ChannelSpec { conversion: Some(cc), ..ChannelSpec::new("a", 0, 0, 8) }
}

/// Read a channel of the first group, and convert it.
fn converted(file: Vec<u8>, channel: usize) -> Vec<mdf::Phys> {
    let mdf = Mdf::from_bytes(file).unwrap();
    let samples = mdf.read(0, channel, None).unwrap();
    Mdf::physical(&mdf.groups()[0].channels[channel], &samples)
}

#[test]
fn a_ring_of_broken_channels_ends() {
    let mut file =
        one_group(vec![ChannelSpec::new("a", 0, 0, 8), ChannelSpec::new("b", 0, 1, 8)], &[1, 2]);
    let at = blocks(&file, b"##CN");
    for (i, &cn) in at.iter().enumerate() {
        // Nothing is left of it but its links, the first of which leads to the other.
        let links = u64::from_le_bytes(file[cn + 16..cn + 24].try_into().unwrap());
        put(&mut file, cn + 8, 24 + 8 * links);
        put(&mut file, cn + 24, at[1 - i] as u64);
    }
    let mdf = Mdf::from_bytes(file).unwrap();
    assert!(mdf.groups()[0].channels.is_empty());
    assert!(mdf.warnings().iter().any(|w| w.contains("loops back")), "{:?}", mdf.warnings());
}

#[test]
fn a_formula_with_any_number_of_operators_does_not_take_the_stack() {
    for (part, n) in [("+X", 1_000_000), ("-(X)", 300_000), ("+X*X", 300_000)] {
        let file =
            one_group(vec![with_conversion(Cc::Formula(format!("X{}", part.repeat(n))))], &[1]);
        converted(file, 0);
    }
    let sum = format!("X{}", "+X".repeat(500));
    let file = one_group(vec![with_conversion(Cc::Formula(sum))], &[2]);
    assert_eq!(converted(file, 0)[0], mdf::Phys::Num(1002.0));
}

#[test]
fn a_table_with_keys_that_are_no_numbers_is_no_panic() {
    let keys = [f64::NAN, 10.0, 0.0, f64::INFINITY];
    for a in keys {
        for b in keys {
            for c in keys {
                let table = vec![(a, 1.0), (b, 2.0), (c, 3.0)];
                for cc in [Cc::TableInterp(table.clone()), Cc::Table(table)] {
                    converted(one_group(vec![with_conversion(cc)], &[5]), 0);
                }
            }
        }
    }
}

#[test]
fn column_storage_without_links_is_an_error() {
    let group = GroupSpec {
        data_bytes: 1,
        channels: vec![ChannelSpec::new("a", 0, 0, 8)],
        records: vec![vec![1]; 3],
        ..Default::default()
    };
    let layout = DataLayout::Column { per_block: 2 };
    let data_groups = vec![DataGroupSpec { rec_id_size: 0, groups: vec![group], layout }];
    let mut file = write(&FileSpec { version: 420, data_groups, ..Default::default() });
    for ld in blocks(&file, b"##LD") {
        put(&mut file, ld + 16, 0);
    }
    exercise(file);
}

#[test]
fn a_text_shorter_than_a_byte_with_a_length_of_its_own_is_no_panic() {
    let mut text = ChannelSpec::new("text", 7, 0, 4);
    text.kind = 5;
    text.signal = Signal::MaxLength(1);
    exercise(one_group(vec![text, ChannelSpec::new("len", 0, 1, 8)], &[1, 2]));
}

#[test]
fn a_group_without_record_bytes_has_no_endless_number_of_records() {
    let mut index = ChannelSpec::new("index", 0, 0, 0);
    index.kind = 6;
    let group = |cycles| GroupSpec {
        channels: vec![index.clone()],
        cycles: Some(cycles),
        ..Default::default()
    };
    let file = |cycles| {
        let data_groups = vec![DataGroupSpec::sorted(group(cycles))];
        write(&FileSpec { data_groups, ..Default::default() })
    };
    let mdf = Mdf::from_bytes(file(u64::MAX / 2)).unwrap();
    assert!(mdf.groups()[0].cycles <= 1 << 28 && !mdf.warnings().is_empty());
    let mdf = Mdf::from_bytes(file(1000)).unwrap();
    assert_eq!((mdf.read(0, 0, None).unwrap().len(), mdf.warnings().len()), (1000, 0));
}

#[test]
fn signal_data_that_is_referred_to_again_and_again_is_not_read_for_ever() {
    let mut text = ChannelSpec::new("text", 10, 0, 64);
    text.kind = 1;
    text.signal = Signal::SignalData { values: vec![vec![7; 4 << 20]], block_size: 0, zip: false };
    let group = GroupSpec {
        data_bytes: 8,
        channels: vec![text],
        records: vec![vec![0; 8]; 20_000],
        ..Default::default()
    };
    let data_groups = vec![DataGroupSpec::sorted(group)];
    let mdf = Mdf::from_bytes(write(&FileSpec { data_groups, ..Default::default() })).unwrap();
    assert!(mdf.read(0, 0, None).is_err());
    assert_eq!(mdf.read(0, 0, Some(5..7)).unwrap().len(), 2);
}

#[cfg(unix)]
#[test]
fn an_attachment_that_is_no_file_or_too_large_is_an_error() {
    let folder = std::env::temp_dir().join(format!("mdf attachments {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let large = std::fs::File::create(folder.join("large.dbc")).unwrap();
    large.set_len(200 << 30).unwrap();
    let attachments = ["/dev/zero", "large.dbc", ".", "none.dbc"].map(|name| AttachmentSpec {
        file_name: name.into(),
        mime: String::new(),
        data: None,
        compress: false,
    });
    let file = write(&FileSpec { attachments: attachments.to_vec(), ..Default::default() });
    std::fs::write(folder.join("a.mf4"), file).unwrap();
    let mdf = Mdf::open(folder.join("a.mf4")).unwrap();
    let read: Vec<bool> = (0..4).map(|i| mdf.attachment_data(i).is_ok()).collect();
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(read, [false; 4]);
}

/// A file with an array of `n` elements, the axis of which has a value for each.
fn array(n: u64, comment: &str) -> Vec<u8> {
    let mut a = ChannelSpec::new("a", 0, 0, 8);
    a.comment = comment.into();
    a.array =
        Some(ArraySpec { dims: vec![2], byte_offset_base: 0, inval_bit_base: 0, inverse: false });
    let mut file = one_group(vec![a], &[1]);
    let mut data = vec![0u8, 0, 1, 0];
    data.extend_from_slice(&(1u32 << 5).to_le_bytes());
    data.extend_from_slice(&[0; 8]);
    data.extend_from_slice(&n.to_le_bytes());
    (0..n).for_each(|i| data.extend_from_slice(&(i as f64).to_le_bytes()));
    let ca = add_block(&mut file, b"##CA", &[0], &data);
    let cn = blocks(&file, b"##CN")[0];
    put(&mut file, cn + 24 + 8, ca);
    file
}

#[test]
fn the_axes_of_an_array_are_not_there_for_each_of_its_elements() {
    let mdf = Mdf::from_bytes(array(60_000, "")).unwrap();
    assert_eq!(mdf.groups()[0].channels.len(), 60_001);
}

#[test]
fn the_comment_of_an_array_is_not_there_for_each_of_its_elements() {
    let mdf = Mdf::from_bytes(array(60_000, &"long ".repeat(100_000))).unwrap();
    assert_eq!(mdf.groups()[0].channels.len(), 60_001);
    let mdf = Mdf::from_bytes(array(3, "short")).unwrap();
    assert_eq!(mdf.groups()[0].channels[2].comment, "short");
}

#[test]
fn an_array_of_very_many_dimensions_is_kept_whole() {
    let mut a = ChannelSpec::new("a", 0, 0, 8);
    let mut dims = vec![1; 60_000];
    dims[0] = 60_000;
    a.array = Some(ArraySpec { dims, byte_offset_base: 0, inval_bit_base: 0, inverse: false });
    let mdf = Mdf::from_bytes(one_group(vec![a], &[1])).unwrap();
    assert_eq!(mdf.groups()[0].channels.len(), 1);
}

#[test]
fn conversions_that_refer_to_the_same_ones_again_and_again_are_there_once() {
    // Each of eight levels refers a hundred times to the one below it.
    let mut file = one_group(vec![with_conversion(Cc::Linear { a: 1.0, b: 0.0 })], &[1]);
    let text = add_block(&mut file, b"##TX", &[], b"one\0");
    let mut below = text;
    for _ in 0..8 {
        let mut links = vec![0u64; 4];
        links.extend([below; 101]);
        let mut data = vec![7u8, 0, 0, 0];
        data.extend_from_slice(&101u16.to_le_bytes());
        data.extend_from_slice(&100u16.to_le_bytes());
        data.extend_from_slice(&[0; 16]);
        (0..100).for_each(|i| data.extend_from_slice(&(i as f64).to_le_bytes()));
        below = add_block(&mut file, b"##CC", &links, &data);
    }
    let cn = blocks(&file, b"##CN")[0];
    put(&mut file, cn + 24 + 8 * 4, below);
    assert_eq!(converted(file, 0)[0], mdf::Phys::Text("one".into()));
}

#[test]
fn bit_fields_within_bit_fields_are_not_followed_for_ever() {
    let mut file = one_group(vec![with_conversion(Cc::Linear { a: 1.0, b: 0.0 })], &[1]);
    let mut below = add_block(&mut file, b"##TX", &[], b"one\0");
    for level in 0..8 {
        let n: u16 = 60;
        let (kind, links) = match level {
            0 => (7u8, vec![0, 0, 0, 0, below]),
            _ => (11, [vec![0u64; 4], vec![below; n as usize]].concat()),
        };
        let mut data = vec![kind, 0, 0, 0];
        data.extend_from_slice(&(links.len() as u16 - 4).to_le_bytes());
        data.extend_from_slice(&if level == 0 { 0 } else { n }.to_le_bytes());
        data.extend_from_slice(&[0; 16]);
        if level > 0 {
            (0..n).for_each(|_| data.extend_from_slice(&u64::MAX.to_le_bytes()));
        }
        below = add_block(&mut file, b"##CC", &links, &data);
    }
    let cn = blocks(&file, b"##CN")[0];
    put(&mut file, cn + 24 + 8 * 4, below);
    converted(file, 0);
}

#[test]
fn a_text_full_of_what_begins_an_entity_is_read_at_once() {
    let start = std::time::Instant::now();
    let text = format!("<CNcomment><TX>{}</TX></CNcomment>", "&".repeat(3_000_000));
    assert_eq!(mdf::comment_and_properties(&text).0.len(), 3_000_000);
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}
