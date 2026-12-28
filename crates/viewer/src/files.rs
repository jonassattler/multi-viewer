//! Opened files and the work done for them off the UI thread: opening, reading whole small
//! files, reading series for plotting, applying DBC files.
//!
//! Every job runs on a thread of its own and reports back through one channel, which the UI
//! drains at the start of each frame. A job counts as busy until its last message is sent,
//! so "nothing busy and nothing queued" means everything asked for has arrived -- what the
//! self-test waits for.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use tsmodel::{
    Dataset, DatasetHandle, F64s, Item, Metadata, SeriesId, TimeBaseId, TimeData, TimeKind, Values,
};

use crate::text::quoted;
use crate::tr;

pub type FileId = u32;

/// One series of one opened file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SeriesKey {
    pub file: FileId,
    pub series: SeriesId,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Opening,
    /// Open; its samples are being read whole (a small file).
    Loading,
    Ready,
    Failed(String),
}

pub struct DbcApplied {
    pub name: String,
    pub report: tsio::DbcReport,
}

pub struct OpenFile {
    pub id: FileId,
    pub path: PathBuf,
    pub status: Status,
    pub handle: Option<Arc<DatasetHandle>>,
    /// The handle's dataset as last seen; replaced when a DBC or a time override changes it.
    pub dataset: Option<Arc<Dataset>>,
    pub load_errors: Vec<String>,
    /// DBC files attached to the file itself (MDF attachments).
    pub embedded_dbcs: Vec<(String, Arc<Vec<u8>>)>,
    /// Whether it holds raw CAN frames a DBC can decode.
    pub has_can: bool,
    pub dbcs: Vec<DbcApplied>,
    pub dbc_busy: bool,
    pub options: tsio::OpenOptions,
    /// How far opening it is.
    pub progress: Arc<tsio::Progress>,
    /// How many of its series have a time that was guessed or is missing; counted when the
    /// dataset changes rather than in every frame, as a file may hold thousands.
    pub unclear: usize,
}

impl OpenFile {
    pub fn new(id: FileId, path: PathBuf, options: tsio::OpenOptions) -> OpenFile {
        OpenFile {
            id,
            path,
            status: Status::Opening,
            handle: None,
            dataset: None,
            load_errors: Vec::new(),
            embedded_dbcs: Vec::new(),
            has_can: false,
            dbcs: Vec::new(),
            dbc_busy: false,
            options,
            progress: Arc::default(),
            unclear: 0,
        }
    }

    pub fn name(&self) -> String {
        name_of(&self.path)
    }

    /// Take the handle's dataset again; whether it changed.
    pub fn refresh(&mut self) -> bool {
        let Some(handle) = &self.handle else { return false };
        let now = handle.dataset();
        let changed = self.dataset.as_ref().is_none_or(|d| !Arc::ptr_eq(d, &now));
        if changed {
            self.unclear = now
                .series
                .iter()
                .filter(|s| {
                    now.time_base(s.time_base).is_some_and(|t| t.confidence.needs_attention())
                })
                .count();
        }
        self.dataset = Some(now);
        changed
    }

    pub fn format(&self) -> Option<FileKind> {
        self.dataset.as_ref().map(|d| FileKind::of(&d.origin.format))
    }
}

/// What a file is called, without the folder it is in.
pub fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// The folder the platform has for a program's data, and in it the viewer's. On Windows there are
/// two: one that is carried to the other computers of a user, and one that is only on this one.
pub fn data_folder(only_here: bool) -> PathBuf {
    let var = |name: &str| {
        std::env::var_os(name).map(PathBuf::from).filter(|p: &PathBuf| p.is_absolute())
    };
    let home = || std::env::home_dir().unwrap_or_default();
    let data = if cfg!(windows) {
        let (name, folder) =
            if only_here { ("LOCALAPPDATA", "Local") } else { ("APPDATA", "Roaming") };
        var(name).unwrap_or_else(|| home().join("AppData").join(folder))
    } else if cfg!(target_os = "macos") {
        home().join("Library").join("Application Support")
    } else {
        var("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local").join("share"))
    };
    data.join("multi-viewer")
}

/// Write a file anew, all of it or nothing: another program never finds half of it, and it is as it
/// was if there is no room for it.
pub fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // Where a link leads, or that would be a file of its own then.
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.part", std::process::id()));
    let part = path.with_file_name(name);
    let written = std::fs::write(&part, bytes).and_then(|()| {
        if let Ok(was) = std::fs::metadata(&path) {
            std::fs::set_permissions(&part, was.permissions())?;
        }
        std::fs::rename(&part, &path)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

/// The folder the platform has for what a program keeps only to be faster the next time, and in
/// it the viewer's.
pub fn cache_folder() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let home = || std::env::home_dir().unwrap_or_default();
    if cfg!(windows) {
        data_folder(true).join("cache")
    } else if cfg!(target_os = "macos") {
        home().join("Library").join("Caches").join("multi-viewer")
    } else {
        var("XDG_CACHE_HOME").unwrap_or_else(|| home().join(".cache")).join("multi-viewer")
    }
}

impl Drop for OpenFile {
    /// Closed while it is being opened, it is not looked through to its end.
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

/// The formats, for the badge in the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FileKind {
    Mdf,
    Rpc3,
    Parquet,
    Hdf5,
    /// CSV and TSV.
    Csv,
    Other,
}

impl FileKind {
    pub fn of(format: &str) -> FileKind {
        match format {
            "MDF" => FileKind::Mdf,
            "RPC III" => FileKind::Rpc3,
            "Parquet" => FileKind::Parquet,
            "HDF5" => FileKind::Hdf5,
            "CSV" | "TSV" => FileKind::Csv,
            _ => FileKind::Other,
        }
    }
}

/// A series ready for plotting: its samples, as the file's cache holds them, and its x.
/// plotcore takes f64s: [`Prepared::y`] gives them, the cached samples themselves when they
/// are f64 already, else made for the moment the lines are made (about 1 ns a sample,
/// beside plotcore's 7) -- so that no second copy of a series is kept for the plot.
pub struct Prepared {
    values: Arc<tsmodel::Values>,
    pub time: TimeData,
    /// The smallest and largest finite x.
    pub x_range: Option<[f64; 2]>,
    /// Whether x never falls: what finding the samples in a window by halving needs.
    sorted: bool,
    /// Those that have an x in the order of that, where they are not in it themselves: once it has
    /// been found.
    order: OnceLock<Arc<[u32]>>,
    /// Its least, its most and its mean, where they are known.
    pub stats: Option<tsmodel::Stats>,
    /// How many different values it has; None where there is none, or more than
    /// [`DISTINCT_MOST`].
    pub distinct: Option<u32>,
}

/// More different values than this are not counted: a series of more is looked at no further.
pub const DISTINCT_MOST: u32 = 1 << 16;

/// How many different values there are among some, if there are any, and no more than `most`.
fn distinct(values: impl Iterator<Item = f64>, most: u32) -> Option<u32> {
    let mut seen: HashSet<u64, BuildHasherDefault<Bits>> = HashSet::default();
    let mut last = None;
    // -0 is 0.
    for bits in values.filter(|v| !v.is_nan()).map(|v| (v + 0.0).to_bits()) {
        // What holds a value for long has it many times in a row.
        if last.replace(bits) != Some(bits) && seen.insert(bits) && seen.len() > most as usize {
            return None;
        }
    }
    (!seen.is_empty()).then_some(seen.len() as u32)
}

/// Hashes the bits of a number, and that fast: every sample of a series is looked up.
#[derive(Default)]
struct Bits(u64);

impl Hasher for Bits {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&b| self.write_u64(self.0 ^ u64::from(b)));
    }

    fn write_u64(&mut self, bits: u64) {
        // The last bits of most numbers are 0: all of them are to count in those of the hash.
        let mixed = (bits ^ bits >> 32).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = mixed ^ mixed >> 32;
    }
}

/// Those of so many samples that have an x, in the order of that.
fn in_order(n: usize, x: impl Fn(usize) -> f64 + Sync) -> Arc<[u32]> {
    // Each part is put in order on a thread of its own: sorting all of them then finds that they are
    // there, and merges them.
    let part = n.div_ceil(tsmodel::reader_threads()).max(1 << 16);
    let parts: Vec<usize> = (0..n).step_by(part).collect();
    let sorted = tsmodel::parallel_map(&parts, |&from| {
        let of = from..(from + part).min(n);
        let mut of: Vec<(f64, u32)> =
            of.map(|i| (x(i), i as u32)).filter(|(x, _)| x.is_finite()).collect();
        of.sort_by(|a, b| a.0.total_cmp(&b.0));
        of
    });
    let mut all = sorted.concat();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().map(|(_, i)| i).collect()
}

/// How many samples without a value [`Prepared::nearest`] goes past: it is asked in every
/// frame the pointer moves in, of every series plotted.
const NEAREST_REACH: usize = 100_000;

impl Prepared {
    /// The samples as f64, NaN where invalid.
    pub fn y(&self) -> F64s {
        F64s::of(&self.values).unwrap_or_else(|| F64s::from(Vec::new()))
    }

    /// Sample `i` as f64, NaN where invalid: one sample, where [`Prepared::y`] makes them all.
    pub fn y_at(&self, i: usize) -> f64 {
        if !self.values.is_valid(i) {
            return f64::NAN;
        }
        self.values.data.get_f64(i).unwrap_or(f64::NAN)
    }

    /// The x of sample `i`.
    pub fn x_at(&self, i: usize) -> f64 {
        match &self.time {
            TimeData::Uniform { start, step, .. } => start + step * i as f64,
            TimeData::Explicit(v) => v[i],
        }
    }

    /// Whether x never falls, so that [`Prepared::within`] finds what it is asked for.
    pub fn in_order(&self) -> bool {
        self.sorted
    }

    /// The samples whose x lies in `lo..=hi`; None where x is not in order and they cannot
    /// be found without walking every sample.
    pub fn within(&self, lo: f64, hi: f64) -> Option<std::ops::Range<usize>> {
        let n = self.len();
        if lo.is_nan() || hi.is_nan() || lo > hi {
            return Some(0..0);
        }
        match &self.time {
            TimeData::Uniform { start, step, .. } if *step > 0.0 => {
                let index = |x: f64| ((x - start) / step).clamp(-1.0, n as f64 + 1.0);
                let first = index(lo).ceil().max(0.0) as usize;
                let end = (index(hi).floor() + 1.0).max(0.0) as usize;
                Some(first.min(n)..end.clamp(first.min(n), n))
            }
            TimeData::Uniform { .. } => None,
            TimeData::Explicit(_) if !self.sorted => None,
            TimeData::Explicit(v) => {
                let v = &v[..n.min(v.len())];
                let first = v.partition_point(|&x| x < lo);
                let end = v.partition_point(|&x| x <= hi);
                Some(first..end.max(first))
            }
        }
    }

    /// The sample with a value whose x is nearest to `x`; the earlier of two as near. None
    /// where none has one, or none within [`NEAREST_REACH`] samples.
    pub fn nearest(&self, x: f64) -> Option<usize> {
        if self.is_empty() || !x.is_finite() {
            return None;
        }
        if let TimeData::Explicit(v) = &self.time {
            if let Some(order) = self.order.get() {
                let at = order.partition_point(|&i| v[i as usize] < x);
                let i = self.nearest_from(at, order.len(), |k| order[k] as usize, x)?;
                return Some(i);
            }
            if !self.sorted {
                // Their order is not known yet. Of many it would take too long to ask each.
                let off = |i: &usize| (self.x_at(*i) - x).abs();
                let few = self.len() <= NEAREST_REACH;
                return (0..self.len())
                    .filter(|_| few)
                    .filter(|i| off(i).is_finite() && self.y_at(*i).is_finite())
                    .min_by(|a, b| off(a).total_cmp(&off(b)));
            }
        }
        // The first sample at or past `x`, where x is in order, either way.
        let n = self.len();
        let at = match &self.time {
            TimeData::Uniform { start, step, .. } if *step != 0.0 => {
                ((x - start) / step).ceil().clamp(0.0, n as f64) as usize
            }
            TimeData::Uniform { .. } => 0,
            TimeData::Explicit(v) => v[..n.min(v.len())].partition_point(|&t| t < x),
        };
        self.nearest_from(at, n, |k| k, x)
    }

    /// The same of `n` samples that are in order, of which `of` says which they are: outwards from
    /// `at`, the nearer of the two sides first.
    fn nearest_from(
        &self,
        at: usize,
        n: usize,
        of: impl Fn(usize) -> usize,
        x: f64,
    ) -> Option<usize> {
        let (mut before, mut after) = (at, at);
        for _ in 0..NEAREST_REACH {
            let left = before.checked_sub(1);
            let right = (after < n).then_some(after);
            let off = |k: usize| (self.x_at(of(k)) - x).abs();
            let k = match (left, right) {
                (Some(l), Some(r)) if off(r) < off(l) => r,
                (Some(l), _) => l,
                (None, Some(r)) => r,
                (None, None) => return None,
            };
            if self.y_at(of(k)).is_finite() {
                return Some(of(k));
            }
            if Some(k) == left {
                before = k;
            } else {
                after = k + 1;
            }
        }
        None
    }

    /// The samples that have an x in the order of that, if they are not in it themselves. Finding it
    /// takes as long as sorting them does, which is for a job to do.
    pub fn order(&self) -> Option<&Arc<[u32]>> {
        if self.sorted {
            return None;
        }
        Some(self.order.get_or_init(|| in_order(self.len(), |i| self.x_at(i))))
    }

    pub fn dtype(&self) -> tsmodel::DType {
        self.values.dtype()
    }

    /// Whether [`Prepared::y`] is the cached samples themselves rather than made anew.
    pub fn is_f64(&self) -> bool {
        matches!(self.values.data, tsmodel::Data::F64(_)) && self.values.validity.is_none()
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.len() == 0
    }

    pub fn new(values: Arc<tsmodel::Values>, time: TimeData) -> Prepared {
        let x_range = match &time {
            TimeData::Uniform { start, step, len } if *len > 0 => {
                let end = start + step * (*len - 1) as f64;
                Some([start.min(end), start.max(end)])
            }
            TimeData::Uniform { .. } => None,
            TimeData::Explicit(v) => {
                let (lo, hi) = v
                    .iter()
                    .filter(|x| x.is_finite())
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &x| {
                        (lo.min(x), hi.max(x))
                    });
                (lo <= hi).then_some([lo, hi])
            }
        };
        let sorted = match &time {
            TimeData::Uniform { step, .. } => *step > 0.0,
            TimeData::Explicit(v) => v.windows(2).all(|w| w[0] <= w[1]),
        };
        let order = OnceLock::new();
        let mut out =
            Prepared { values, time, x_range, sorted, order, stats: None, distinct: None };
        out.distinct = distinct((0..out.len()).map(|i| out.y_at(i)), DISTINCT_MOST);
        out
    }
}

pub struct Opened {
    pub handle: Arc<DatasetHandle>,
    pub embedded_dbcs: Vec<(String, Vec<u8>)>,
    pub has_can: bool,
}

pub enum Msg {
    Opened {
        file: FileId,
        result: Result<Opened, String>,
    },
    Loaded {
        file: FileId,
        errors: Vec<String>,
    },
    Series {
        key: SeriesKey,
        stamp: u64,
        result: Result<Arc<Prepared>, String>,
    },
    /// The path a file was on, for request `stamp`.
    Path {
        key: crate::geo::PathKey,
        stamp: u64,
        result: Result<tsmodel::Track, String>,
    },
    /// What a file says about one of its groups or series.
    Attributes {
        file: FileId,
        of: Item,
        result: Result<Metadata, String>,
    },
    Dbc {
        file: FileId,
        name: String,
        result: Result<tsio::DbcReport, String>,
    },
    /// What is known of the post processing scripts, for request `stamp`.
    Scripts {
        stamp: u64,
        result: Result<Vec<crate::post::Script>, crate::post::Failure>,
    },
    /// What a script made, for request `stamp` of the result `id`.
    Post {
        id: FileId,
        stamp: u64,
        result: Result<crate::post::made::Made, crate::post::Failure>,
    },
    /// Which Python the setting `python` names.
    Python {
        python: String,
        result: Result<crate::post::Hello, crate::post::Failure>,
    },
    /// The image of the watermark.
    Watermark {
        path: String,
        result: Result<egui::ColorImage, String>,
    },
    /// A picture of plots was made, or one to be looked at first.
    Export(crate::export::Done),
    /// The maps there are, after something was done to them.
    Maps(crate::geo::maps::Done),
    /// What a job for the AI came to.
    Ai(crate::ai::Done),
    /// Files chosen in a dialog, and what for.
    Picked {
        paths: Vec<PathBuf>,
        purpose: Pick,
    },
}

/// What files are picked in a dialog for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Measurement files, to open.
    Open,
    /// A DBC file, to decode one file's CAN frames.
    Dbc(FileId),
    /// A DBC file, to decode the CAN frames of every open file that holds them.
    DbcAll,
    /// A Python interpreter, for the Post Processing dialog.
    Interpreter,
    /// The folder of a Python environment, likewise.
    Environment,
    /// The folder of the scripts, likewise.
    Scripts,
    /// An image, for the Watermarking dialog.
    Watermark,
    /// A map, for the Maps dialog: to copy, or to use where it is.
    Map { copy: bool },
}

impl Pick {
    fn title(self) -> &'static str {
        match self {
            Pick::Open => tr!("chrome-pick-open"),
            Pick::Dbc(_) => tr!("chrome-pick-dbc"),
            Pick::DbcAll => tr!("chrome-pick-dbc-all"),
            Pick::Interpreter => tr!("chrome-pick-python"),
            Pick::Environment => tr!("chrome-pick-environment"),
            Pick::Scripts => tr!("chrome-pick-scripts"),
            Pick::Watermark => tr!("chrome-pick-watermark"),
            Pick::Map { copy: true } => tr!("chrome-pick-map-copy"),
            Pick::Map { copy: false } => tr!("chrome-pick-map-use"),
        }
    }
}

pub struct Jobs {
    run: Runner,
    rx: Receiver<Msg>,
}

/// What starts jobs: for those who have something made while they have nothing of the app.
#[derive(Clone)]
pub struct Runner {
    tx: Sender<Msg>,
    busy: Arc<AtomicUsize>,
    /// How many of them nothing is said of.
    quiet: Arc<AtomicUsize>,
    repaint: Option<egui::Context>,
}

/// Something that a job makes, for whoever had it made to look for in every frame.
pub struct Later<T>(Arc<OnceLock<T>>);

impl<T> Clone for Later<T> {
    fn clone(&self) -> Self {
        Later(self.0.clone())
    }
}

impl<T> Later<T> {
    /// What is there already.
    pub fn now(it: T) -> Later<T> {
        Later(Arc::new(OnceLock::from(it)))
    }

    pub fn get(&self) -> Option<&T> {
        self.0.get()
    }
}

impl Default for Jobs {
    fn default() -> Self {
        let (tx, rx) = channel();
        let run = Runner { tx, busy: Arc::default(), quiet: Arc::default(), repaint: None };
        Jobs { run, rx }
    }
}

impl std::ops::Deref for Jobs {
    type Target = Runner;

    fn deref(&self) -> &Runner {
        &self.run
    }
}

impl Jobs {
    /// Wake the UI when a job reports.
    pub fn set_repaint(&mut self, ctx: egui::Context) {
        self.run.repaint = Some(ctx);
    }

    /// Everything reported since the last call.
    pub fn poll(&self) -> Vec<Msg> {
        self.rx.try_iter().collect()
    }
}

impl Runner {
    /// Another one, to be kept.
    pub fn runner(&self) -> Runner {
        self.clone()
    }

    /// Run `work` on a thread of its own; it sends what it finds through the sender.
    pub fn spawn(&self, work: impl FnOnce(&(dyn Fn(Msg) + Sync)) + Send + 'static) {
        let tx = self.tx.clone();
        let busy = self.busy.clone();
        let repaint = self.repaint.clone();
        // What it finds may be said to the user.
        let locale = crate::i18n::current();
        busy.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            crate::i18n::set(locale);
            let send = |msg: Msg| {
                let _ = tx.send(msg);
                if let Some(ctx) = &repaint {
                    ctx.request_repaint();
                }
            };
            // A panic in a reader is a bug, but must not leave the job counted as busy.
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&send)));
            if outcome.is_err() {
                eprintln!("multi-viewer: a background job panicked");
            }
            busy.fetch_sub(1, Ordering::SeqCst);
            if let Some(ctx) = &repaint {
                ctx.request_repaint();
            }
        });
    }

    /// The same for work that is not worth a card that says so.
    pub fn spawn_quietly(&self, work: impl FnOnce(&(dyn Fn(Msg) + Sync)) + Send + 'static) {
        struct Quiet(Arc<AtomicUsize>);
        impl Drop for Quiet {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        self.quiet.fetch_add(1, Ordering::SeqCst);
        let quiet = Quiet(self.quiet.clone());
        self.spawn(move |send| {
            let _quiet = quiet;
            work(send);
        });
    }

    /// Have something made, without a card that says so.
    pub fn later<T: Send + Sync + 'static>(
        &self,
        make: impl FnOnce() -> T + Send + 'static,
    ) -> Later<T> {
        let there = Arc::new(OnceLock::new());
        let put = there.clone();
        self.spawn_quietly(move |_| {
            let _ = put.set(make());
        });
        Later(there)
    }

    /// Jobs still running.
    pub fn busy(&self) -> usize {
        self.busy.load(Ordering::SeqCst)
    }

    /// Those of them that something is said of.
    pub fn loud(&self) -> usize {
        self.busy().saturating_sub(self.quiet.load(Ordering::SeqCst))
    }
}

/// Open a file and, when it is small, read it whole: two messages.
pub fn open_job(
    jobs: &Jobs,
    file: FileId,
    path: PathBuf,
    options: tsio::OpenOptions,
    progress: Arc<tsio::Progress>,
) {
    jobs.spawn(move |send| {
        let open = || tsio::open_watched(&path, &options, &progress).map_err(quoted);
        // A panic is a bug, but must not leave the file "opening" for ever.
        let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(open))
            .unwrap_or_else(|_| Err(tr!("chrome-file-bug").to_owned()));
        let handle = match opened {
            Ok(h) => h,
            Err(e) => {
                send(Msg::Opened { file, result: Err(e) });
                return;
            }
        };
        let ds = handle.dataset();
        let has_can = !tsio::can_frames(&ds).is_empty();
        let embedded_dbcs = if ds.origin.format == "MDF" {
            tsio::embedded_dbcs(&path).unwrap_or_default()
        } else {
            Vec::new()
        };
        let small = tsio::is_small(&handle, &options);
        send(Msg::Opened {
            file,
            result: Ok(Opened { handle: handle.clone(), embedded_dbcs, has_can }),
        });
        if small {
            let errors = handle
                .load_all()
                .into_iter()
                .map(|(id, e)| {
                    let name =
                        ds.series(id).map_or_else(|| format!("#{}", id.0), |s| s.name.clone());
                    quoted(format!("{name}: {e}"))
                })
                .collect();
            send(Msg::Loaded { file, errors });
        }
    });
}

/// Read series of one file for plotting: in as few passes as the format allows, the passes
/// in parallel, each series sent on as soon as it is ready -- so the first plots fill while
/// the rest are read, and the UI takes them in over several frames.
pub fn series_job(
    jobs: &Jobs,
    handle: Arc<DatasetHandle>,
    file: FileId,
    wanted: Vec<(SeriesId, u64)>,
) {
    jobs.spawn(move |send| {
        let stamps: HashMap<SeriesId, u64> = wanted.iter().copied().collect();
        let mut ids: Vec<SeriesId> = wanted.iter().map(|(id, _)| *id).collect();
        let mut there: HashSet<SeriesId> = ids.iter().copied().collect();
        // The series that are their x as well (an MDF master channel, an index): read in the same
        // pass as the series of their group.
        let ds = handle.dataset();
        for &(id, _) in &wanted {
            let tb = ds.series(id).and_then(|s| ds.time_base(s.time_base));
            if let Some(x) = tb.and_then(|t| t.kind.series()) {
                if there.insert(x) {
                    ids.push(x);
                }
            }
        }
        // Batches of x alone first (a Parquet time column), so that the series after them
        // do not each read it; what is cached already as batches of one, last.
        let is_wanted = |id: &SeriesId| stamps.contains_key(id);
        let (x_only, mut batches): (Vec<_>, Vec<_>) =
            handle.batches(&ids).into_iter().partition(|b| !b.iter().any(is_wanted));
        tsmodel::parallel(&x_only, |batch| {
            handle.load_many(batch);
        });
        batches.extend(ids.iter().filter(|&&id| handle.is_cached(id)).map(|&id| vec![id]));
        // So with a time the file's reader makes of one of its datasets.
        if ds.origin.format == tsio::Format::Hdf5.name() {
            let mut times: Vec<TimeBaseId> = wanted
                .iter()
                .filter_map(|(id, _)| ds.time_base(ds.series(*id)?.time_base))
                .filter(|tb| matches!(tb.kind, TimeKind::Source))
                .map(|tb| tb.id)
                .collect();
            times.sort_unstable();
            times.dedup();
            tsmodel::parallel(&times, |&tb| {
                // It is cached, or fails again for each of its series, which then say so.
                let _ = handle.time(tb);
            });
        }
        let out_of_order: Mutex<Vec<Arc<Prepared>>> = Mutex::default();
        tsmodel::parallel(&batches, |batch| {
            let failed: HashMap<SeriesId, String> =
                handle.load_many(batch).into_iter().map(|(id, e)| (id, quoted(e))).collect();
            // Each is there to be seen as soon as it is ready, and those of one batch, which can be
            // hundreds, are made ready side by side.
            tsmodel::parallel(batch, |&id| {
                let Some(&stamp) = stamps.get(&id) else { return };
                let key = SeriesKey { file, series: id };
                let result = match failed.get(&id) {
                    Some(e) => Err(e.clone()),
                    None => prepare(&handle, id),
                };
                if let Some(of) = result.as_ref().ok().filter(|of| !of.in_order()) {
                    out_of_order.lock().unwrap_or_else(|e| e.into_inner()).push(of.clone());
                }
                send(Msg::Series { key, stamp, result });
            });
        });
        // They are seen by now: what is still to be found is where the pointer is on them.
        let out_of_order = out_of_order.into_inner().unwrap_or_else(|e| e.into_inner());
        put_in_order(&out_of_order);
    });
}

/// Find the order of the samples of each: once for those that have one x.
fn put_in_order(those: &[Arc<Prepared>]) {
    let mut by_x: HashMap<(*const f64, usize), Vec<&Prepared>> = HashMap::new();
    for of in those {
        let x = match &of.time {
            TimeData::Explicit(x) => x.as_ptr(),
            TimeData::Uniform { .. } => continue,
        };
        by_x.entry((x, of.len())).or_default().push(of);
    }
    let by_x: Vec<Vec<&Prepared>> = by_x.into_values().collect();
    for those in by_x {
        let Some(order) = those[0].order().cloned() else { continue };
        for of in &those[1..] {
            let _ = of.order.set(order.clone());
        }
    }
}

fn prepare(handle: &DatasetHandle, id: SeriesId) -> Result<Arc<Prepared>, String> {
    let values = handle.series(id).map_err(quoted)?;
    if !values.dtype().is_plottable() {
        return Err(tr!("plots-no-values", dtype = values.dtype().to_string()));
    }
    let time = handle.time_of(id).map_err(quoted)?;
    // Reckoned when they were read.
    let stats = handle.stats(id).or_else(|| values.stats());
    let ds = handle.dataset();
    let sparse = ds.series(id).and_then(|s| ds.time_base(s.time_base)).is_some_and(|b| b.sparse);
    let (values, time) = if sparse { without_empty(values, time) } else { (values, time) };
    Ok(Arc::new(Prepared { stats, ..Prepared::new(values, time) }))
}

/// Only those samples that have a value, for the line to go on from each to the next.
fn without_empty(values: Arc<Values>, time: TimeData) -> (Arc<Values>, TimeData) {
    let known = values.known();
    if known.len() == values.len() {
        return (values, time);
    }
    let times = match &time {
        TimeData::Uniform { start, step, .. } => {
            known.iter().map(|&i| start + step * i as f64).collect()
        }
        TimeData::Explicit(t) => known.iter().map(|&i| t[i]).collect::<Vec<_>>(),
    };
    (Arc::new(values.pick(&known)), TimeData::Explicit(F64s::from(times)))
}

/// Read what a file says about one of its groups or series.
pub fn attributes_job(jobs: &Jobs, handle: Arc<DatasetHandle>, file: FileId, of: Item) {
    jobs.spawn(move |send| {
        let result = handle.metadata(of).map(Option::unwrap_or_default).map_err(quoted);
        send(Msg::Attributes { file, of, result });
    });
}

/// Decode a file's CAN frames with a DBC file, given by path or by its bytes.
pub fn dbc_job(
    jobs: &Jobs,
    handle: Arc<DatasetHandle>,
    file: FileId,
    name: String,
    source: DbcSource,
) {
    jobs.spawn(move |send| {
        let result = (|| {
            let bytes = match source {
                DbcSource::Path(p) => {
                    std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?
                }
                DbcSource::Bytes(b) => b.as_ref().clone(),
            };
            let db = dbc::Database::from_bytes(&bytes).map_err(quoted)?;
            tsio::apply_dbc(&handle, Arc::new(db), &name, None).map_err(quoted)
        })();
        send(Msg::Dbc { file, name, result });
    });
}

#[derive(Clone)]
pub enum DbcSource {
    Path(PathBuf),
    Bytes(Arc<Vec<u8>>),
}

/// Ask for files in the system dialog without stopping the UI where the platform allows.
pub fn pick_job(jobs: &Jobs, purpose: Pick, start: Option<&Path>) {
    let start = start.map(Path::to_path_buf);
    let ask = move || {
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = &start {
            dialog = dialog.set_directory(dir);
        }
        dialog = dialog.set_title(purpose.title());
        let all = |d: rfd::FileDialog| d.add_filter(tr!("chrome-filter-all"), &["*"]);
        let one = |picked: Option<PathBuf>| picked.into_iter().collect();
        let paths = match purpose {
            Pick::Open => {
                let formats = [
                    "mf4", "MF4", "mdf", "MDF", "dat", "rsp", "tim", "drv", "rpc", "rpc3",
                    "parquet", "pq", "h5", "H5", "hdf5", "hdf", "he5", "nc", "mat", "csv", "CSV",
                    "tsv", "TSV", "tab",
                ];
                let dialog = all(dialog.add_filter(tr!("chrome-filter-data"), &formats));
                dialog.pick_files().unwrap_or_default()
            }
            Pick::Dbc(_) | Pick::DbcAll => {
                one(all(dialog.add_filter("DBC files", &["dbc", "DBC"])).pick_file())
            }
            Pick::Watermark => {
                let formats = ["png", "PNG", "jpg", "JPG", "jpeg", "JPEG", "svg", "SVG"];
                one(all(dialog.add_filter(tr!("chrome-filter-images"), &formats)).pick_file())
            }
            Pick::Map { .. } => {
                let formats = ["mbtiles", "MBTILES", "MBTiles"];
                one(all(dialog.add_filter(tr!("chrome-filter-maps"), &formats)).pick_file())
            }
            Pick::Interpreter if cfg!(windows) => {
                one(all(dialog.add_filter(tr!("chrome-filter-programs"), &["exe"])).pick_file())
            }
            Pick::Interpreter => one(dialog.pick_file()),
            Pick::Environment | Pick::Scripts => one(dialog.pick_folder()),
        };
        Msg::Picked { paths, purpose }
    };
    // macOS wants its dialogs on the main thread.
    if cfg!(target_os = "macos") {
        let msg = ask();
        jobs.spawn(move |send| send(msg));
    } else {
        jobs.spawn(move |send| send(ask()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepared(time: TimeData, n: usize) -> Prepared {
        let data = tsmodel::Data::I32((0..n as i32).collect());
        Prepared::new(Arc::new(tsmodel::Values::from(data)), time)
    }

    #[test]
    fn the_samples_in_a_window_are_found_by_their_x() {
        let p = prepared(TimeData::Uniform { start: 1.0, step: 0.5, len: 10 }, 10);
        // x: 1.0, 1.5, … 5.5
        assert_eq!(p.within(1.5, 2.5), Some(1..4));
        assert_eq!(p.within(1.6, 2.4), Some(2..3));
        assert_eq!(p.within(-10.0, 100.0), Some(0..10));
        assert_eq!(p.within(6.0, 7.0), Some(10..10));
        assert_eq!(p.within(-3.0, 0.0), Some(0..0));
        assert_eq!(p.x_at(3), 2.5);
        assert_eq!(p.y_at(3), 3.0);

        let x = vec![0.0, 0.1, 0.1, 0.4, 1.0];
        let p = prepared(TimeData::Explicit(F64s::from(x)), 5);
        assert_eq!(p.within(0.1, 0.5), Some(1..4));
        assert_eq!(p.within(0.2, 0.3), Some(3..3));
        let p = prepared(TimeData::Explicit(F64s::from(vec![0.0, 2.0, 1.0])), 3);
        assert_eq!(p.within(0.0, 1.0), None, "x out of order cannot be halved");
    }

    #[test]
    fn the_sample_nearest_to_an_x_is_found() {
        let p = prepared(TimeData::Uniform { start: 1.0, step: 0.5, len: 10 }, 10);
        // x: 1.0, 1.5, … 5.5
        for (x, i) in [(-9.0, 0), (1.0, 0), (1.2, 0), (1.3, 1), (2.75, 3), (5.5, 9), (99.0, 9)] {
            assert_eq!(p.nearest(x), Some(i), "{x}");
        }
        assert_eq!(p.nearest(f64::NAN), None);
        assert_eq!(prepared(TimeData::Explicit(F64s::from(Vec::new())), 0).nearest(1.0), None);

        let explicit = |x: &[f64]| prepared(TimeData::Explicit(F64s::from(x.to_vec())), x.len());
        let p = explicit(&[0.0, 0.1, 0.1, 0.4, 1.0]);
        for (x, i) in [(-1.0, 0), (0.04, 0), (0.3, 3), (0.6, 3), (0.8, 4), (7.0, 4)] {
            assert_eq!(p.nearest(x), Some(i), "{x}");
        }
        // Out of order, it is looked for among them all.
        assert_eq!(explicit(&[0.0, 2.0, 1.0]).nearest(1.2), Some(2));
        // The same once their order has been found, which more than that have to have.
        let x: Vec<f64> =
            (0..300_000u32).map(|i| f64::from(i.wrapping_mul(7919) % 300_007)).collect();
        let p = explicit(&x);
        assert_eq!(p.nearest(1000.2), None);
        let order = p.order().unwrap();
        assert!(order.windows(2).all(|w| x[w[0] as usize] <= x[w[1] as usize]));
        for at in [-5.0, 0.0, 1000.2, 77_777.4, 150_000.0, 1e9] {
            let off = |i: usize| (x[i] - at).abs();
            let nearest = (0..x.len()).map(off).fold(f64::INFINITY, f64::min);
            assert_eq!(p.nearest(at).map(off), Some(nearest), "{at}");
        }
        // Backwards.
        let p = prepared(TimeData::Uniform { start: 5.0, step: -1.0, len: 5 }, 5);
        assert_eq!(p.nearest(3.9), Some(1));
        assert_eq!(p.nearest(-3.0), Some(4));
    }

    #[test]
    fn different_values_are_counted_up_to_so_many() {
        let of = |v: Vec<f64>, most| distinct(v.into_iter(), most);
        assert_eq!(of(vec![1.5, 1.5, 2.5, f64::NAN, 1.5, 0.0, -0.0], 9), Some(3));
        // As many as may be are counted, and one more is too many.
        let many = |n: u32| (0..3 * n).map(|i| f64::from(i % n) * 0.1).collect::<Vec<_>>();
        assert_eq!((of(many(256), 256), of(many(257), 256)), (Some(256), None));
        assert_eq!(of(many(DISTINCT_MOST), DISTINCT_MOST), Some(DISTINCT_MOST));
        // Nothing has no values, not few.
        assert_eq!((of(vec![f64::NAN; 3], 9), of(Vec::new(), 9)), (None, None));
        // Numbers that differ in their first bits alone are told apart, and fast.
        let powers = (0..2000).map(|i| 2f64.powi(i - 1000)).collect();
        assert_eq!(of(powers, 5000), Some(2000));
        assert_eq!(
            prepared(TimeData::Uniform { start: 0.0, step: 1.0, len: 10 }, 10).distinct,
            Some(10)
        );
    }

    #[test]
    fn the_nearest_sample_is_one_with_a_value() {
        let nan = f64::NAN;
        let y = |y: Vec<f64>| {
            let time = TimeData::Uniform { start: 0.0, step: 1.0, len: y.len() as u64 };
            Prepared::new(Arc::new(tsmodel::Values::from(tsmodel::Data::F64(y))), time)
        };
        let p = y(vec![7.0, nan, nan, nan, 9.0, nan]);
        for (x, i) in [(1.0, 0), (1.9, 0), (2.1, 4), (3.0, 4), (5.0, 4), (0.0, 0)] {
            assert_eq!(p.nearest(x), Some(i), "{x}");
        }
        assert_eq!(y(vec![nan; 4]).nearest(2.0), None);
    }
}
