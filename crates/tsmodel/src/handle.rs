//! An opened file: its [`Dataset`], the sources that read it, and the cache of everything
//! read so far. Once a series has been read it stays in memory until the file is closed --
//! the requirement is that data, once read, remains cached.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use crate::dataset::{Confidence, Dataset, Quantity, SeriesId, TimeBaseId, TimeKind};
use crate::error::{check_range, Error, Result};
use crate::meta::Metadata;
use crate::source::{Context, Item, Source, TimeData};
use crate::ucum::Unit;
use crate::values::{F64s, Stats, Values};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Series(SeriesId),
    Time(TimeBaseId),
}

enum Entry {
    Values(Arc<Values>, Option<Stats>),
    Time(F64s),
}

impl Entry {
    fn byte_size(&self) -> usize {
        match self {
            Entry::Values(v, _) => v.byte_size(),
            // A time that is a series' own samples is counted with the series.
            Entry::Time(t) if t.is_shared() => 0,
            Entry::Time(t) => t.len() * 8,
        }
    }
}

/// The source of a dataset that is in no file ([`DatasetHandle::in_memory`]): its samples are
/// in the handle's cache from the start, and only a time that was overridden is asked for
/// again.
struct InMemory {
    times: Vec<Option<F64s>>,
}

impl Source for InMemory {
    fn read_series(
        &self,
        _ctx: &dyn Context,
        id: SeriesId,
        _range: Option<Range<u64>>,
    ) -> Result<Values> {
        // Every one was cached when the handle was made, and the cache drops none.
        Err(Error::UnknownSeries(id.0))
    }

    fn read_time(
        &self,
        _ctx: &dyn Context,
        id: TimeBaseId,
        range: Option<Range<u64>>,
    ) -> Result<Vec<f64>> {
        let time = self.times.get(id.0 as usize).and_then(Option::as_ref);
        let time = time.ok_or(Error::UnknownTimeBase(id.0))?;
        Ok(match range {
            Some(r) => {
                check_range(&r, time.len() as u64)?;
                time[r.start as usize..r.end as usize].to_vec()
            }
            None => time.to_vec(),
        })
    }
}

/// What the user can say about a time base the file left unclear.
#[derive(Clone, Debug, PartialEq)]
pub enum TimeOverride {
    /// x_i = start + i * step, in seconds.
    Uniform { start: f64, step: f64 },
    /// x_i = start + n_i * step, in seconds, where n_i are the values of this series (same length,
    /// integers), or the number of the sample. Samples without a value are left out.
    Counted { index: Option<SeriesId>, start: f64, step: f64 },
    /// The values of this series (same length, numeric) are the x.
    Series(SeriesId),
    /// Back to what the file said.
    Reset,
}

pub struct DatasetHandle {
    dataset: RwLock<Arc<Dataset>>,
    sources: RwLock<Vec<Arc<dyn Source>>>,
    cache: Mutex<HashMap<Key, Entry>>,
    bytes: AtomicUsize,
}

impl std::fmt::Debug for DatasetHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatasetHandle")
            .field("path", &self.dataset().origin.path)
            .field("cached_bytes", &self.cache_bytes())
            .finish()
    }
}

impl DatasetHandle {
    pub fn new(dataset: Dataset, source: Arc<dyn Source>) -> Arc<DatasetHandle> {
        Arc::new(DatasetHandle {
            dataset: RwLock::new(Arc::new(dataset)),
            sources: RwLock::new(vec![source]),
            cache: Mutex::new(HashMap::new()),
            bytes: AtomicUsize::new(0),
        })
    }

    /// A dataset that is in no file, such as one computed from another: `values` are the
    /// samples of its series, in their order, and `times` the x of its time bases, in theirs
    /// -- None for one that is evenly spaced or a series' own values. An x shared with the
    /// dataset it was computed from stays shared.
    pub fn in_memory(
        dataset: Dataset,
        values: Vec<Values>,
        times: Vec<Option<F64s>>,
    ) -> Result<Arc<DatasetHandle>> {
        dataset.validate().map_err(Error::format)?;
        if values.len() != dataset.series.len() || times.len() != dataset.time_bases.len() {
            return Err(Error::format("samples for other series than the dataset lists"));
        }
        for (tb, time) in dataset.time_bases.iter().zip(&times) {
            let given = time.as_ref().map(|t| t.len() as u64);
            let wanted = (tb.kind == TimeKind::Source).then_some(tb.len);
            if given != wanted {
                return Err(Error::format(format!(
                    "time base {}: {given:?} values given, {wanted:?} expected",
                    tb.name
                )));
            }
        }
        let handle = DatasetHandle::new(dataset, Arc::new(InMemory { times: times.clone() }));
        for (i, v) in values.into_iter().enumerate() {
            let id = SeriesId(i as u32);
            handle.check_len(id, &v)?;
            handle.store(id, v);
        }
        for (i, t) in times.into_iter().enumerate() {
            if let Some(t) = t {
                handle.insert(Key::Time(TimeBaseId(i as u32)), Entry::Time(t));
            }
        }
        Ok(handle)
    }

    /// A snapshot of the dataset; cheap. It changes when an overlay is added or a time base
    /// is overridden.
    pub fn dataset(&self) -> Arc<Dataset> {
        self.dataset.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn source(&self, index: u16) -> Result<Arc<dyn Source>> {
        self.sources
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(index as usize)
            .cloned()
            .ok_or_else(|| Error::format(format!("no source {index}")))
    }

    fn cached(&self, key: Key) -> Option<Arc<Values>> {
        match self.cache.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
            Some(Entry::Values(v, _)) => Some(v.clone()),
            _ => None,
        }
    }

    fn insert(&self, key: Key, entry: Entry) {
        let size = entry.byte_size();
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = cache.insert(key, entry) {
            self.bytes.fetch_sub(old.byte_size(), Ordering::Relaxed);
        }
        self.bytes.fetch_add(size, Ordering::Relaxed);
    }

    fn check_len(&self, id: SeriesId, values: &Values) -> Result<()> {
        let ds = self.dataset();
        let info = ds.series(id).ok_or(Error::UnknownSeries(id.0))?;
        if values.len() as u64 != info.len {
            return Err(Error::format(format!(
                "{}: read {} samples, expected {}",
                info.name,
                values.len(),
                info.len
            )));
        }
        Ok(())
    }

    /// A whole series, from the cache or read and then cached.
    pub fn series(&self, id: SeriesId) -> Result<Arc<Values>> {
        if let Some(v) = self.cached(Key::Series(id)) {
            return Ok(v);
        }
        let ds = self.dataset();
        let info = ds.series(id).ok_or(Error::UnknownSeries(id.0))?;
        let source = self.source(info.source)?;
        let values = read(&*source, || source.read_series(self, id, None))?;
        self.check_len(id, &values)?;
        Ok(self.store(id, values))
    }

    fn store(&self, id: SeriesId, values: Values) -> Arc<Values> {
        let stats = values.stats();
        let values = Arc::new(values);
        self.insert(Key::Series(id), Entry::Values(values.clone(), stats));
        values
    }

    /// Part of a series: sliced from the cache when it is there, else read without caching
    /// (a range is a look, not a load).
    pub fn series_range(&self, id: SeriesId, range: Range<u64>) -> Result<Values> {
        let ds = self.dataset();
        let info = ds.series(id).ok_or(Error::UnknownSeries(id.0))?;
        check_range(&range, info.len)?;
        if let Some(v) = self.cached(Key::Series(id)) {
            return Ok(v.slice(range.start as usize, range.end as usize));
        }
        let source = self.source(info.source)?;
        let values = read(&*source, || source.read_series(self, id, Some(range.clone())))?;
        if values.len() as u64 != range.end - range.start {
            return Err(Error::format(format!(
                "{}: range read gave {} samples, expected {}",
                info.name,
                values.len(),
                range.end - range.start
            )));
        }
        Ok(values)
    }

    /// The series of `ids` not cached yet, in the batches their sources read best together
    /// (see [`Source::batch_of`]), in the order they were asked for.
    pub fn batches(&self, ids: &[SeriesId]) -> Vec<Vec<SeriesId>> {
        let ds = self.dataset();
        let mut order: Vec<(u16, u64)> = Vec::new();
        let mut by_batch: HashMap<(u16, u64), Vec<SeriesId>> = HashMap::new();
        for &id in ids {
            if self.is_cached(id) {
                continue;
            }
            let Some(info) = ds.series(id) else { continue };
            let batch = self.source(info.source).map_or(u64::from(id.0), |s| s.batch_of(id));
            let key = (info.source, batch);
            let list = by_batch.entry(key).or_default();
            if list.is_empty() {
                order.push(key);
            }
            if !list.contains(&id) {
                list.push(id);
            }
        }
        order.into_iter().filter_map(|k| by_batch.remove(&k)).collect()
    }

    /// Read every series in `ids` that is not cached yet, in as few passes as each source
    /// allows, the batches in parallel. Returns the errors, by series; the rest are cached.
    pub fn load_many(&self, ids: &[SeriesId]) -> Vec<(SeriesId, Error)> {
        let batches = self.batches(ids);
        let errors = Mutex::new(Vec::new());
        let read = |batch: &[SeriesId]| {
            let ds = self.dataset();
            let Some(index) = batch.first().and_then(|&id| ds.series(id)).map(|s| s.source) else {
                return;
            };
            let source = match self.source(index) {
                Ok(s) => s,
                Err(e) => {
                    let mut errors = errors.lock().unwrap_or_else(PoisonError::into_inner);
                    errors.extend(batch.iter().map(|&id| (id, Error::format(e.to_string()))));
                    return;
                }
            };
            let results = read(&*source, || Ok(source.read_many(self, batch)));
            let results = match results {
                Ok(results) if results.len() == batch.len() => results,
                Ok(_) => batch.iter().map(|_| Err(Error::format("it was not read"))).collect(),
                Err(e) => {
                    let why = e.to_string();
                    batch.iter().map(|_| Err(Error::format(why.clone()))).collect()
                }
            };
            for (&id, result) in batch.iter().zip(results) {
                match result.and_then(|v| self.check_len(id, &v).map(|()| v)) {
                    Ok(values) => {
                        self.store(id, values);
                    }
                    Err(e) => errors.lock().unwrap_or_else(PoisonError::into_inner).push((id, e)),
                }
            }
        };
        parallel(&batches, |b| read(b));
        errors.into_inner().unwrap_or_else(PoisonError::into_inner)
    }

    /// Read the whole file into the cache (small files are read eagerly).
    pub fn load_all(&self) -> Vec<(SeriesId, Error)> {
        let ids: Vec<SeriesId> = self.dataset().series.iter().map(|s| s.id).collect();
        self.load_many(&ids)
    }

    pub fn is_cached(&self, id: SeriesId) -> bool {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner).contains_key(&Key::Series(id))
    }

    pub fn stats(&self, id: SeriesId) -> Option<Stats> {
        match self.cache.lock().unwrap_or_else(PoisonError::into_inner).get(&Key::Series(id)) {
            Some(Entry::Values(_, s)) => *s,
            _ => None,
        }
    }

    /// Bytes held by the cache.
    pub fn cache_bytes(&self) -> usize {
        self.bytes.load(Ordering::Relaxed)
    }

    /// The x values of a time base, honouring any override.
    pub fn time(&self, id: TimeBaseId) -> Result<TimeData> {
        let ds = self.dataset();
        let tb = ds.time_base(id).ok_or(Error::UnknownTimeBase(id.0))?;
        match &tb.kind {
            TimeKind::Uniform { start, step } => {
                Ok(TimeData::Uniform { start: *start, step: *step, len: tb.len })
            }
            TimeKind::Counted { index: None, start, step } => {
                Ok(TimeData::Uniform { start: *start, step: *step, len: tb.len })
            }
            kind => {
                if let Some(Entry::Time(t)) =
                    self.cache.lock().unwrap_or_else(PoisonError::into_inner).get(&Key::Time(id))
                {
                    return Ok(TimeData::Explicit(t.clone()));
                }
                let values = match kind {
                    TimeKind::Series(sid) => {
                        let v = self.series(*sid)?;
                        F64s::of(&v).ok_or_else(|| {
                            Error::format(format!("time series {} is not numeric", sid.0))
                        })?
                    }
                    TimeKind::Counted { index: Some(sid), start, step } => {
                        let name = ds.series(*sid).map_or("", |s| s.name.as_str());
                        let index = self.series(*sid)?;
                        F64s::from(counted(&index, name, *start, *step)?)
                    }
                    _ => {
                        let source = self.source(tb.source)?;
                        F64s::from(read(&*source, || source.read_time(self, id, None))?)
                    }
                };
                if values.len() as u64 != tb.len {
                    return Err(Error::format(format!(
                        "time base {}: read {} values, expected {}",
                        tb.name,
                        values.len(),
                        tb.len
                    )));
                }
                // While it was read the user may have said that the time is another one. These are
                // not the times to be found from then on.
                let now = self.dataset.read().unwrap_or_else(PoisonError::into_inner);
                if now.time_base(id).is_some_and(|is| is.kind == tb.kind) {
                    self.insert(Key::Time(id), Entry::Time(values.clone()));
                }
                drop(now);
                Ok(TimeData::Explicit(values))
            }
        }
    }

    /// The x values belonging to a series.
    pub fn time_of(&self, id: SeriesId) -> Result<TimeData> {
        let tb = self.dataset().series(id).ok_or(Error::UnknownSeries(id.0))?.time_base;
        self.time(tb)
    }

    /// What the file says about a group or a series beyond what the dataset holds of it, read
    /// now; None where the dataset holds it all.
    pub fn metadata(&self, of: Item) -> Result<Option<Metadata>> {
        let source = match of {
            // An overlay describes its groups whole.
            Item::Group(_) => 0,
            Item::Series(id) => self.dataset().series(id).ok_or(Error::UnknownSeries(id.0))?.source,
        };
        let source = self.source(source)?;
        read(&*source, || source.read_metadata(self, of))
    }

    /// Replace (or restore) the x of every series sharing `id`.
    pub fn set_time_override(&self, id: TimeBaseId, change: TimeOverride) -> Result<()> {
        let mut guard = self.dataset.write().unwrap_or_else(PoisonError::into_inner);
        let mut ds = (**guard).clone();
        let picked = match &change {
            TimeOverride::Series(sid) | TimeOverride::Counted { index: Some(sid), .. } => {
                let s = ds.series(*sid).ok_or(Error::UnknownSeries(sid.0))?;
                Some((s.name.clone(), s.unit.clone(), s.len, s.dtype))
            }
            _ => None,
        };
        let tb = ds.time_bases.get_mut(id.0 as usize).ok_or(Error::UnknownTimeBase(id.0))?;
        if change == TimeOverride::Reset {
            if let Some(original) = tb.original.take() {
                *tb = *original;
            }
        } else {
            let even = |start: f64, step: f64| {
                let fine = step.is_finite() && step > 0.0 && start.is_finite();
                fine.then_some(())
                    .ok_or_else(|| Error::format("the step must be a positive number"))
            };
            let original = tb.original.take().unwrap_or_else(|| Box::new(tb.clone()));
            tb.sparse = matches!(change, TimeOverride::Counted { .. });
            match (change, picked) {
                (TimeOverride::Uniform { start, step }, _) => {
                    even(start, step)?;
                    tb.kind = TimeKind::Uniform { start, step };
                    tb.unit = Unit::from_raw("s");
                    tb.note = Some(format!("set by the user: start {start}, step {step}"));
                }
                (TimeOverride::Counted { index, start, step }, picked) => {
                    even(start, step)?;
                    let by = match picked {
                        None => "the number of the sample".to_owned(),
                        Some((name, _, len, dtype)) if len != tb.len || !dtype.is_integer() => {
                            return Err(Error::format(format!(
                                "{name} cannot be the index: it needs {} integers",
                                tb.len
                            )));
                        }
                        Some((name, ..)) => name,
                    };
                    tb.kind = TimeKind::Counted { index, start, step };
                    tb.unit = Unit::from_raw("s");
                    tb.note = Some(format!("set by the user: start {start} + {by} × {step}"));
                }
                (TimeOverride::Series(sid), Some((name, unit, len, dtype))) => {
                    if len != tb.len || !dtype.is_numeric() {
                        return Err(Error::format(format!(
                            "{name} cannot be the time: it needs {} numeric samples",
                            tb.len
                        )));
                    }
                    tb.kind = TimeKind::Series(sid);
                    tb.unit = unit;
                    tb.note = Some(format!("set by the user: the values of {name}"));
                }
                _ => unreachable!("Reset is handled above and Series always has a pick"),
            }
            tb.original = Some(original);
            tb.quantity = Quantity::Time;
            tb.confidence = Confidence::User;
        }
        *guard = Arc::new(ds);
        drop(guard);
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = cache.remove(&Key::Time(id)) {
            self.bytes.fetch_sub(old.byte_size(), Ordering::Relaxed);
        }
        Ok(())
    }

    /// Add a source that reads series it adds to the dataset itself (decoded bus signals).
    /// `build` gets a copy of the dataset and the new source's index; it adds groups, time
    /// bases and series (with `source` set to that index) and returns the source.
    pub fn add_overlay<F>(&self, build: F) -> Result<u16>
    where
        F: FnOnce(&mut Dataset, u16) -> Result<Arc<dyn Source>>,
    {
        let mut guard = self.dataset.write().unwrap_or_else(PoisonError::into_inner);
        let mut sources = self.sources.write().unwrap_or_else(PoisonError::into_inner);
        let index = u16::try_from(sources.len()).map_err(|_| Error::format("too many overlays"))?;
        let mut ds = (**guard).clone();
        let source = build(&mut ds, index)?;
        sources.push(source);
        *guard = Arc::new(ds);
        Ok(index)
    }
}

impl Context for DatasetHandle {
    fn dataset(&self) -> Arc<Dataset> {
        DatasetHandle::dataset(self)
    }

    fn series(&self, id: SeriesId) -> Result<Arc<Values>> {
        DatasetHandle::series(self, id)
    }

    fn time(&self, id: TimeBaseId) -> Result<TimeData> {
        DatasetHandle::time(self, id)
    }
}

/// The times that an index counts. It is said where it does not: where it has no value, and where it
/// goes back.
fn counted(index: &Values, name: &str, start: f64, step: f64) -> Result<Vec<f64>> {
    let mut last = f64::NEG_INFINITY;
    let time = |i: usize| {
        let n = index.data.get_f64(i).filter(|_| index.is_valid(i));
        let n = n.ok_or_else(|| Error::format(format!("the index {name} is empty in row {i}")))?;
        if n < last {
            return Err(Error::format(format!(
                "the index {name} goes back in row {i}: {n} after {last}"
            )));
        }
        last = n;
        Ok(start + n * step)
    };
    (0..index.len()).map(time).collect()
}

/// How many threads read at once: the machine's, up to eight -- reading is mostly memory
/// bandwidth past that.
pub fn reader_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8)
}

/// What `make` makes of every item, in their order, spread over the threads as in [`parallel`].
pub fn parallel_map<T: Sync, R: Send>(items: &[T], make: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let made: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    let all: Vec<(&T, &Mutex<Option<R>>)> = items.iter().zip(&made).collect();
    parallel(&all, |(item, made)| {
        *made.lock().unwrap_or_else(|e| e.into_inner()) = Some(make(item));
    });
    let made = made.into_iter().map(|made| made.into_inner().unwrap_or_else(|e| e.into_inner()));
    made.flatten().collect()
}

/// What a source reads. A file may hold what no reader thought of: a panic is an error of what was
/// asked for, and no more than that.
pub fn guarded<T>(read: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read))
        .unwrap_or_else(|_| Err(Error::format("it is damaged, or its reader has a bug")))
}

/// What a source reads, if that was in its file.
fn read<T>(source: &dyn Source, read: impl FnOnce() -> Result<T>) -> Result<T> {
    let out = guarded(read);
    // Before what a reader makes of a file with nothing in it.
    source.check()?;
    out
}

/// `work` on every item, spread over [`reader_threads`] scoped threads; on this thread
/// alone when there is one item.
pub fn parallel<T: Sync>(items: &[T], work: impl Fn(&T) + Sync) {
    if items.len() <= 1 {
        items.iter().for_each(&work);
        return;
    }
    let next = AtomicUsize::new(0);
    let some = || loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        let Some(item) = items.get(i) else { break };
        work(item);
    };
    std::thread::scope(|s| {
        let threads = 0..reader_threads().min(items.len());
        let spawned = threads.map(|_| std::thread::Builder::new().spawn_scoped(s, some));
        // Where the system has no thread to give, this one does it.
        if spawned.filter(|thread| thread.is_ok()).count() == 0 {
            some();
        }
    });
}
