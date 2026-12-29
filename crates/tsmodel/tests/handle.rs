//! The handle's contract, checked against a source that counts its reads.

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tsmodel::*;

/// Two series on a shared explicit time column and one on a uniform base.
struct Mock {
    reads: AtomicUsize,
}

const N: u64 = 5;

fn dataset() -> Dataset {
    let mut ds = Dataset::new(Origin {
        path: "mock.bin".into(),
        format: "mock".into(),
        format_version: None,
        size: 0,
        modified: None,
    });
    let g = ds.add_group("g", GroupKind::Channels, None);
    // Time base 0 is filled in after its series exists.
    let tb = ds.add_time_base(TimeBase::index(TimeBaseId(0), "idx", N, "placeholder"));
    let mut t = SeriesInfo::new(SeriesId(0), "time", DType::F64, N, tb);
    t.group = Some(g);
    t.is_master = true;
    let t = ds.add_series(t);
    ds.time_bases[0].kind = TimeKind::Series(t);
    ds.time_bases[0].confidence = Confidence::Certain;
    let mut a = SeriesInfo::new(SeriesId(0), "a", DType::I32, N, tb);
    a.group = Some(g);
    ds.add_series(a);
    let tb2 = ds.add_time_base(TimeBase::index(TimeBaseId(0), "i", 3, "no time column"));
    ds.add_series(SeriesInfo::new(SeriesId(0), "text", DType::Str, 3, tb2));
    ds.validate().unwrap();
    ds
}

impl Source for Mock {
    fn read_series(
        &self,
        _ctx: &dyn Context,
        id: SeriesId,
        range: Option<Range<u64>>,
    ) -> Result<Values> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let full: Values = match id.0 {
            0 => Data::F64(vec![0.0, 0.5, 1.0, 2.0, 4.0]).into(),
            1 => Values::new(
                Data::I32(vec![10, 20, 30, 40, 50]),
                Some(Bitmap::from_bools(&[true, true, false, true, true])),
            ),
            2 => Data::strings(["x", "y", "z"]).into(),
            _ => return Err(Error::UnknownSeries(id.0)),
        };
        Ok(match range {
            Some(r) => full.slice(r.start as usize, r.end as usize),
            None => full,
        })
    }
}

fn handle() -> (Arc<DatasetHandle>, Arc<Mock>) {
    let mock = Arc::new(Mock { reads: AtomicUsize::new(0) });
    (DatasetHandle::new(dataset(), mock.clone()), mock)
}

#[test]
fn reads_once_then_serves_from_cache() {
    let (h, mock) = handle();
    assert!(!h.is_cached(SeriesId(1)));
    let a = h.series(SeriesId(1)).unwrap();
    let b = h.series(SeriesId(1)).unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(mock.reads.load(Ordering::SeqCst), 1);
    assert!(h.is_cached(SeriesId(1)));
    let s = h.stats(SeriesId(1)).unwrap();
    assert_eq!((s.valid, s.min, s.max), (4, 10.0, 50.0));
    assert!(h.cache_bytes() >= 5 * 4);
}

#[test]
fn range_reads_slice_the_cache_or_go_to_the_source_uncached() {
    let (h, mock) = handle();
    let r = h.series_range(SeriesId(0), 1..3).unwrap();
    assert_eq!(r.data, Data::F64(vec![0.5, 1.0]));
    assert!(!h.is_cached(SeriesId(0)), "a range read must not count as a load");
    h.series(SeriesId(0)).unwrap();
    let before = mock.reads.load(Ordering::SeqCst);
    assert_eq!(h.series_range(SeriesId(0), 3..5).unwrap().data, Data::F64(vec![2.0, 4.0]));
    assert_eq!(mock.reads.load(Ordering::SeqCst), before);
    assert!(matches!(h.series_range(SeriesId(0), 3..9), Err(Error::Range { .. })));
}

#[test]
fn batches_and_parallel_loads() {
    let (h, mock) = handle();
    // By default a series is a batch of its own: in the order asked for, once each.
    let ids = [SeriesId(1), SeriesId(0), SeriesId(1), SeriesId(2)];
    assert_eq!(h.batches(&ids), [[SeriesId(1)], [SeriesId(0)], [SeriesId(2)]]);
    // Read on threads, each once.
    assert!(h.load_many(&ids).is_empty());
    assert_eq!(mock.reads.load(Ordering::SeqCst), 3);
    assert!(h.batches(&ids).is_empty(), "nothing left to read");
    assert!(h.load_many(&ids).is_empty());
    assert_eq!(mock.reads.load(Ordering::SeqCst), 3);

    let seen = AtomicUsize::new(0);
    let items: Vec<usize> = (1..=100).collect();
    parallel(&items, |&i| {
        seen.fetch_add(i, Ordering::SeqCst);
    });
    assert_eq!(seen.into_inner(), 5050, "every item once");
}

#[test]
fn f64_samples_are_shared_not_copied() {
    let (h, _) = handle();
    // f64 without gaps: the cached samples themselves, and the time base is them too.
    let time = h.series(SeriesId(0)).unwrap();
    let own = F64s::of(&time).unwrap();
    assert!(own.is_shared());
    let TimeData::Explicit(x) = h.time_of(SeriesId(1)).unwrap() else { panic!("explicit") };
    assert!(F64s::same(&x, &own));
    // Integers with an invalid sample: made, NaN where invalid.
    let a = F64s::of(&h.series(SeriesId(1)).unwrap()).unwrap();
    assert!(!a.is_shared());
    assert_eq!((a[1], a[3]), (20.0, 40.0));
    assert!(a[2].is_nan());
    assert!(F64s::of(&h.series(SeriesId(2)).unwrap()).is_none(), "text is no number");
}

#[test]
fn time_from_a_series_is_shared() {
    let (h, _) = handle();
    let t = h.time_of(SeriesId(1)).unwrap();
    assert_eq!(t, TimeData::Explicit(vec![0.0, 0.5, 1.0, 2.0, 4.0].into()));
    let t2 = h.time_of(SeriesId(0)).unwrap();
    match (t, t2) {
        (TimeData::Explicit(a), TimeData::Explicit(b)) => assert!(F64s::same(&a, &b)),
        _ => panic!("explicit expected"),
    }
    assert_eq!(
        h.time_of(SeriesId(2)).unwrap(),
        TimeData::Uniform { start: 0.0, step: 1.0, len: 3 }
    );
}

#[test]
fn overriding_and_resetting_a_time_base() {
    let (h, _) = handle();
    let tb = TimeBaseId(1);
    assert!(h.dataset().time_base(tb).unwrap().confidence.needs_attention());
    h.set_time_override(tb, TimeOverride::Uniform { start: 10.0, step: 0.5 }).unwrap();
    let ds = h.dataset();
    let t = ds.time_base(tb).unwrap();
    assert_eq!(t.confidence, Confidence::User);
    assert_eq!(t.quantity, Quantity::Time);
    assert_eq!(h.time(tb).unwrap().last(), Some(11.0));
    // A second override keeps the file's original for the reset.
    h.set_time_override(tb, TimeOverride::Uniform { start: 0.0, step: 2.0 }).unwrap();
    h.set_time_override(tb, TimeOverride::Reset).unwrap();
    let t = h.dataset().time_base(tb).unwrap().clone();
    assert_eq!(t.confidence, Confidence::Unknown);
    assert!(t.original.is_none());
    assert!(h.set_time_override(tb, TimeOverride::Uniform { start: 0.0, step: 0.0 }).is_err());
    // The wrong length, or a non-numeric series, cannot be time.
    assert!(h.set_time_override(tb, TimeOverride::Series(SeriesId(0))).is_err());
    assert!(h.set_time_override(tb, TimeOverride::Series(SeriesId(2))).is_err());
}

#[test]
fn a_time_counted_by_the_samples_or_by_an_index() {
    let mut ds = Dataset::new(dataset().origin);
    let tb = ds.add_time_base(TimeBase::index(TimeBaseId(0), "rows", 4, "no time column"));
    let mut add =
        |name: &str, dtype| ds.add_series(SeriesInfo::new(SeriesId(0), name, dtype, 4, tb));
    let [value, numbers, index] =
        [("value", DType::F64), ("numbers", DType::F64), ("Index", DType::I64)]
            .map(|(n, t)| add(n, t));
    let [empty, back] = [("empty", DType::I32), ("back", DType::I32)].map(|(n, t)| add(n, t));
    assert_eq!(ds.index_candidates(tb), [index, empty, back], "integers, what is called one first");
    let some = Some(Bitmap::from_bools(&[true, true, false, true]));
    let all = vec![
        Data::F64(vec![1.0, f64::NAN, 3.0, 4.0]).into(),
        Data::F64(vec![0.0, 1.0, 2.0, 3.0]).into(),
        Data::I64(vec![0, 3, 3, 10]).into(),
        Values::new(Data::I32(vec![0, 1, 2, 3]), some),
        Data::I32(vec![0, 5, 4, 6]).into(),
    ];
    let h = DatasetHandle::in_memory(ds, all, vec![None]).unwrap();
    let set =
        |index, start, step| h.set_time_override(tb, TimeOverride::Counted { index, start, step });
    // By their number there is nothing to read.
    set(None, 1.0, 0.5).unwrap();
    assert_eq!(h.time(tb).unwrap(), TimeData::Uniform { start: 1.0, step: 0.5, len: 4 });
    let is = h.dataset().time_base(tb).unwrap().clone();
    assert!(is.sparse && is.confidence == Confidence::User && is.unit.label() == "s");
    set(Some(index), 1.0, 0.5).unwrap();
    assert_eq!(h.time_of(value).unwrap().to_vec(), [1.0, 2.5, 2.5, 6.0]);
    h.dataset().validate().unwrap();
    // What an index cannot be is said, with where.
    let said = |index| {
        set(Some(index), 0.0, 1.0).unwrap();
        h.time(tb).unwrap_err().to_string()
    };
    assert_eq!(said(empty), "the index empty is empty in row 2");
    assert_eq!(said(back), "the index back goes back in row 2: 4 after 5");
    assert!(set(Some(numbers), 0.0, 1.0).unwrap_err().to_string().contains("4 integers"));
    for (start, step) in [(0.0, 0.0), (0.0, -1.0), (f64::NAN, 1.0), (0.0, f64::INFINITY)] {
        assert!(set(None, start, step).is_err(), "{start} {step}");
    }
    // Set in another way, or given back, nothing is left out any more.
    h.set_time_override(tb, TimeOverride::Uniform { start: 0.0, step: 1.0 }).unwrap();
    assert!(!h.dataset().time_base(tb).unwrap().sparse);
    set(None, 0.0, 1.0).unwrap();
    h.set_time_override(tb, TimeOverride::Reset).unwrap();
    let is = h.dataset().time_base(tb).unwrap().clone();
    assert!(!is.sparse && is.quantity == Quantity::Index && is.original.is_none());
}

#[test]
fn overriding_with_another_series_invalidates_the_cached_time() {
    let (h, _) = handle();
    let tb = TimeBaseId(0);
    assert_eq!(h.time(tb).unwrap().last(), Some(4.0));
    h.set_time_override(tb, TimeOverride::Series(SeriesId(1))).unwrap();
    let t = h.time(tb).unwrap().to_vec();
    assert_eq!(&t[..2], &[10.0, 20.0]);
    assert!(t[2].is_nan(), "an invalid sample of the time series is NaN");
}

#[test]
fn load_many_reports_failures_and_caches_the_rest() {
    let (h, _) = handle();
    let errors = h.load_all();
    assert!(errors.is_empty(), "{errors:?}");
    assert!((0..3).all(|i| h.is_cached(SeriesId(i))));
}

/// An overlay that derives a series from another one through the context.
struct Doubler {
    from: SeriesId,
}

impl Source for Doubler {
    fn read_series(
        &self,
        ctx: &dyn Context,
        _id: SeriesId,
        _r: Option<Range<u64>>,
    ) -> Result<Values> {
        let base = ctx.series(self.from)?;
        Ok(Data::F64(base.to_f64().unwrap().iter().map(|x| x * 2.0).collect()).into())
    }
}

#[test]
fn overlays_add_series_read_through_the_context() {
    let (h, _) = handle();
    let index = h
        .add_overlay(|ds, index| {
            let mut s = SeriesInfo::new(SeriesId(0), "a*2", DType::F64, N, TimeBaseId(0));
            s.source = index;
            ds.add_series(s);
            Ok(Arc::new(Doubler { from: SeriesId(1) }))
        })
        .unwrap();
    assert_eq!(index, 1);
    let ds = h.dataset();
    assert_eq!(ds.series.len(), 4);
    ds.validate().unwrap();
    let v = h.series(SeriesId(3)).unwrap().to_f64().unwrap();
    assert_eq!(v[0], 20.0);
    assert!(h.is_cached(SeriesId(1)), "the overlay's input is cached too");
}

/// A source that returns the wrong number of samples is an error, not a cached lie.
struct Short;
impl Source for Short {
    fn read_series(&self, _: &dyn Context, _: SeriesId, _: Option<Range<u64>>) -> Result<Values> {
        Ok(Data::F64(vec![1.0]).into())
    }
}

#[test]
fn length_mismatch_is_an_error() {
    let h = DatasetHandle::new(dataset(), Arc::new(Short));
    assert!(h.series(SeriesId(1)).is_err());
    assert!(!h.is_cached(SeriesId(1)));
    assert_eq!(h.load_all().len(), 3);
}

/// Two series of a dataset that is in no file: one on a time of its own, one evenly spaced.
fn computed(values: usize, times: usize) -> Result<Arc<DatasetHandle>> {
    let mut ds = Dataset::new(dataset().origin);
    let mut tb = TimeBase::uniform(TimeBaseId(0), "computed", 3, 0.0, 1.0);
    tb.kind = TimeKind::Source;
    let own = ds.add_time_base(tb);
    let even = ds.add_time_base(TimeBase::uniform(TimeBaseId(0), "even", 2, 1.0, 0.5));
    ds.add_series(SeriesInfo::new(SeriesId(0), "a", DType::F64, 3, own));
    ds.add_series(SeriesInfo::new(SeriesId(0), "b", DType::F64, 2, even));
    let a = Values::from(Data::F64((0..values).map(|i| i as f64).collect()));
    let b = Values::from(Data::F64(vec![7.0, f64::NAN]));
    let time = F64s::from((0..times).map(|i| i as f64 * 0.1).collect::<Vec<_>>());
    DatasetHandle::in_memory(ds, vec![a, b], vec![Some(time), None])
}

#[test]
fn a_dataset_in_memory_reads_as_one_from_a_file() {
    let h = computed(3, 3).unwrap();
    assert!(h.is_cached(SeriesId(0)) && h.is_cached(SeriesId(1)));
    assert_eq!(h.series(SeriesId(0)).unwrap().to_f64().unwrap(), [0.0, 1.0, 2.0]);
    assert_eq!(h.series_range(SeriesId(0), 1..2).unwrap().len(), 1);
    assert_eq!(h.stats(SeriesId(1)).map(|s| (s.count, s.valid, s.max)), Some((2, 1, 7.0)));
    assert_eq!(h.time_of(SeriesId(0)).unwrap().to_vec(), [0.0, 0.1, 0.2]);
    assert_eq!(h.time_of(SeriesId(1)).unwrap().to_vec(), [1.0, 1.5]);
    assert_eq!(h.cache_bytes(), 8 * (3 + 2 + 3));
    assert!(h.load_all().is_empty());
    // A time set by hand is given back, though no file has it.
    let tb = TimeBaseId(0);
    h.set_time_override(tb, TimeOverride::Uniform { start: 0.0, step: 2.0 }).unwrap();
    assert_eq!(h.time(tb).unwrap().last(), Some(4.0));
    h.set_time_override(tb, TimeOverride::Reset).unwrap();
    assert_eq!(h.time(tb).unwrap().last(), Some(0.2));
}

#[test]
fn a_dataset_in_memory_needs_samples_that_fit_it() {
    assert!(computed(2, 3).is_err(), "a series too short");
    assert!(computed(3, 4).is_err(), "a time too long");
    let mut ds = Dataset::new(dataset().origin);
    ds.add_time_base(TimeBase::uniform(TimeBaseId(0), "even", 2, 1.0, 0.5));
    assert!(DatasetHandle::in_memory(ds, vec![], vec![]).is_err(), "a time base left out");
}

/// A source whose time is read slowly: it waits for the user to change it meanwhile.
struct Slow {
    begun: std::sync::Barrier,
    changed: std::sync::Barrier,
}

impl Source for Slow {
    fn read_series(
        &self,
        _ctx: &dyn Context,
        id: SeriesId,
        _range: Option<Range<u64>>,
    ) -> Result<Values> {
        Ok(match id.0 {
            0 => {
                self.begun.wait();
                self.changed.wait();
                Data::F64(vec![0.0, 0.5, 1.0, 2.0, 4.0]).into()
            }
            _ => Data::I32(vec![10, 20, 30, 40, 50]).into(),
        })
    }
}

#[test]
fn a_time_that_is_changed_while_it_is_read_is_the_new_one_from_then_on() {
    let slow =
        Arc::new(Slow { begun: std::sync::Barrier::new(2), changed: std::sync::Barrier::new(2) });
    let h = DatasetHandle::new(dataset(), slow.clone());
    std::thread::scope(|s| {
        let reading = s.spawn(|| h.time(TimeBaseId(0)).unwrap());
        slow.begun.wait();
        h.set_time_override(TimeBaseId(0), TimeOverride::Series(SeriesId(1))).unwrap();
        slow.changed.wait();
        assert_eq!(reading.join().unwrap().last(), Some(4.0), "what was asked for");
    });
    assert_eq!(h.time(TimeBaseId(0)).unwrap().last(), Some(50.0));
}

#[test]
fn a_value_between_two_ranges_is_in_the_one_that_begins_there() {
    let range = |lo: f64, hi: f64, text: &str| (lo, hi, text.to_owned());
    let table = ValueTable {
        entries: vec![range(0.0, 10.0, "low"), range(10.0, 20.0, "high"), range(30.0, 30.0, "one")],
        default: Some("else".into()),
    };
    for (raw, text) in [(0.0, "low"), (9.9, "low"), (10.0, "high"), (20.0, "high"), (30.0, "one")] {
        assert_eq!(table.lookup(raw), Some(text), "{raw}");
    }
    assert_eq!(table.lookup(25.0), Some("else"));
    assert_eq!(table.lookup(f64::NAN), Some("else"));
}

/// A reader that a damaged file makes panic.
struct Panics;

impl Source for Panics {
    fn read_series(
        &self,
        _ctx: &dyn Context,
        id: SeriesId,
        _range: Option<Range<u64>>,
    ) -> Result<Values> {
        match id.0 {
            1 => panic!("a value nobody thought of"),
            2 => Ok(Data::strings(["x", "y", "z"]).into()),
            _ => Ok(Data::F64(vec![0.0, 0.5, 1.0, 2.0, 4.0]).into()),
        }
    }

    fn read_metadata(&self, _ctx: &dyn Context, _of: Item) -> Result<Option<Metadata>> {
        panic!("nor of this")
    }
}

#[test]
fn a_reader_that_panics_fails_for_what_was_asked_and_nothing_else() {
    let handle = DatasetHandle::new(dataset(), Arc::new(Panics));
    let failed = handle.load_all();
    assert_eq!(failed.iter().map(|(id, _)| id.0).collect::<Vec<_>>(), [1]);
    assert!(handle.is_cached(SeriesId(0)) && handle.is_cached(SeriesId(2)));
    assert!(handle.series(SeriesId(1)).is_err());
    assert!(handle.series_range(SeriesId(1), 0..2).is_err());
    assert!(handle.metadata(Item::Series(SeriesId(0))).is_err());
    // Nor is the handle of no use after one while it is changed.
    let build = || handle.add_overlay(|_, _| panic!("in a DBC"));
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(build)).is_err());
    assert_eq!(handle.dataset().series.len(), 3);
    assert!(handle.series(SeriesId(0)).is_ok());
}
