//! Damaged and random input: parsing and decoding may give warnings, never panics.

use std::path::Path;

use dbc::Database;
use proptest::prelude::*;

fn layouts() -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/dbc");
    std::fs::read(dir.join("layouts.dbc")).unwrap()
}

fn exercise(bytes: &[u8], payload: &[u8]) {
    let Ok(db) = Database::from_bytes(bytes) else { return };
    for m in &db.messages {
        let _ = m.decode(payload);
        let _ = db.is_fd(m);
        let _ = db.cycle_time_ms(m);
        for s in &m.signals {
            let _ = s.raw(payload);
            let mut out = payload.to_vec();
            s.encode_bits(&mut out, u64::MAX);
        }
    }
    let _ = db.find(0x123, false, dbc::Match::J1939);
}

#[test]
fn every_truncation_and_many_edits() {
    let base = layouts();
    let payload: Vec<u8> = (0..64u8).map(|i| i.wrapping_mul(37)).collect();
    for cut in (0..base.len()).step_by(7) {
        exercise(&base[..cut], &payload);
    }
    for pos in (0..base.len()).step_by(13) {
        for v in [b'"', b';', b'\n', b' ', b'|', b'-', 0xFF, b'9'] {
            let mut b = base.clone();
            b[pos] = v;
            exercise(&b, &payload[..(pos % 65)]);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, ..ProptestConfig::default() })]

    #[test]
    fn random_text_never_panics(text in "(BO_|SG_|CM_|BA_|VAL_|SG_MUL_VAL_|SIG_VALTYPE_| |\n|:|\\||@|[0-9]{1,3}|-|\\+|\\(|\\)|\\[|\\]|,|;|\"|m[0-9]M?|M|x)*", payload in proptest::collection::vec(any::<u8>(), 0..64)) {
        exercise(text.as_bytes(), &payload);
    }

    #[test]
    fn random_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        exercise(&bytes, &bytes);
    }
}
