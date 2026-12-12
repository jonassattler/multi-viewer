use proptest::prelude::*;
use tsmodel::ucum::{is_valid, to_ucum};
use tsmodel::*;

proptest! {
    /// Whatever text a file holds, mapping it never panics, and every code it produces is
    /// itself valid UCUM.
    #[test]
    fn ucum_output_is_always_valid(raw in "\\PC{0,12}") {
        let (code, status) = to_ucum(&raw);
        if let Some(code) = code {
            prop_assert!(is_valid(&code), "{raw:?} -> {code:?} ({status:?})");
        }
    }

    #[test]
    fn ucum_output_from_unit_like_text_is_valid(raw in "[a-zA-Z°µ²/*. ^0-9\\-]{1,10}") {
        if let (Some(code), _) = to_ucum(&raw) {
            prop_assert!(is_valid(&code), "{raw:?} -> {code:?}");
        }
    }

    #[test]
    fn slicing_matches_vec_slicing(v in prop::collection::vec(any::<i32>(), 0..200), a in 0usize..200, b in 0usize..200) {
        let (lo, hi) = (a.min(b).min(v.len()), a.max(b).min(v.len()));
        let valid: Vec<bool> = v.iter().map(|x| x % 3 != 0).collect();
        let values = Values::new(Data::I32(v.clone()), Some(Bitmap::from_bools(&valid)));
        let s = values.slice(lo, hi);
        prop_assert_eq!(&s.data, &Data::I32(v[lo..hi].to_vec()));
        for i in 0..(hi - lo) {
            prop_assert_eq!(s.is_valid(i), valid[lo + i]);
        }
        let f = s.to_f64().unwrap();
        for i in 0..(hi - lo) {
            if valid[lo + i] { prop_assert_eq!(f[i], v[lo + i] as f64) } else { prop_assert!(f[i].is_nan()) }
        }
    }

    #[test]
    fn bitmap_push_matches_bools(bits in prop::collection::vec(any::<bool>(), 0..300)) {
        let mut b = Bitmap::default();
        for &x in &bits { b.push(x); }
        prop_assert_eq!(b.clone(), Bitmap::from_bools(&bits));
        prop_assert_eq!(b.count_set(), bits.iter().filter(|x| **x).count());
    }
}
