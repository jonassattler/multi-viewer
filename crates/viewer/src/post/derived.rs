//! What a script made of a series, and the work of making it: which results have to be made
//! again, the request to Python, and the dataset out of its answer.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use tsmodel::{
    Confidence, DType, Data, Dataset, DatasetHandle, F64s, MetaValue, Metadata, Origin, Quantity,
    SeriesId, SeriesInfo, TimeBase, TimeBaseId, TimeData, TimeKind, UcumStatus, Unit, Values,
};

use super::python::{Config, Message, Python, Stopper};
use super::{said, spoken, Changed, Failure, Registry, Script};
use crate::app::{App, SeriesData};
use crate::files::{FileId, Jobs, Msg, SeriesKey};
use crate::units::{self, Measure};

/// How long a result may take to be made again before its row says so: less, and the row would
/// flicker while a setting is dragged.
const PATIENCE: Duration = Duration::from_millis(300);

/// A time series a script makes of another.
pub struct Derived {
    /// Its id, out of the same numbers as the files'.
    pub id: FileId,
    pub source: SeriesKey,
    /// The script's key, and its name when it was last read.
    pub script: String,
    pub name: String,
    pub settings: Changed,
    /// The result, once there is one; gone while the script fails.
    pub handle: Option<Arc<DatasetHandle>>,
    /// The result's dataset, or one that has its name and no samples.
    pub dataset: Arc<Dataset>,
    pub failure: Option<Failure>,
    /// The number of the request Python works on for it.
    running: Option<u64>,
    /// Whether it has to be made again: something it depends on changed.
    stale: bool,
    /// Since when it is stale or being made.
    since: Instant,
}

impl Derived {
    /// Its one series.
    pub fn key(&self) -> SeriesKey {
        SeriesKey { file: self.id, series: SeriesId(0) }
    }

    /// Whether it is being made, or is about to be.
    pub fn busy(&self) -> bool {
        self.stale || self.running.is_some()
    }

    /// Whether its row is to say that it is being made.
    pub fn keeps_waiting(&self) -> bool {
        self.busy() && (self.handle.is_none() || self.since.elapsed() > PATIENCE)
    }

    /// Its name below its source: the script's, and the settings that are not the default.
    pub fn label(&self) -> String {
        if self.settings.is_empty() {
            return self.name.clone();
        }
        let set: Vec<String> =
            self.settings.iter().map(|(k, v)| format!("{} = {}", spoken(k), said(v))).collect();
        format!("{} ({})", self.name, set.join(", "))
    }

    fn spoil(&mut self) {
        if !self.busy() {
            self.since = Instant::now();
        }
        self.stale = true;
    }

    /// There is no result, for this reason.
    fn fail(&mut self, failure: Failure) {
        (self.stale, self.running, self.handle) = (false, None, None);
        self.dataset = Arc::new(nothing(&self.dataset));
        self.failure = Some(failure);
    }
}

/// The dataset of a result that is not there: its name, and no samples.
fn nothing(of: &Dataset) -> Dataset {
    let mut ds = of.clone();
    ds.series[0].len = 0;
    ds.time_bases[0] = TimeBase::uniform(TimeBaseId(0), "", 0, 0.0, 1.0);
    ds
}

/// What a result's dataset is before there is a result: `name` is the series'.
fn blank(origin: Origin, start_time_ns: Option<i64>, name: &str) -> Dataset {
    let mut ds = Dataset::new(Origin { format: "Post Processing".into(), ..origin });
    ds.start_time_ns = start_time_ns;
    let tb = ds.add_time_base(TimeBase::uniform(TimeBaseId(0), "", 0, 0.0, 1.0));
    ds.add_series(SeriesInfo::new(SeriesId(0), name, DType::F64, 0, tb));
    ds
}

// --- what a script is told -------------------------------------------------------------------

fn meta_json(v: &MetaValue) -> Value {
    match v {
        MetaValue::Bool(v) => json!(v),
        MetaValue::Int(v) => json!(v),
        MetaValue::UInt(v) => json!(v),
        MetaValue::Float(v) => json!(v),
        MetaValue::Text(v) => json!(v),
        MetaValue::Bytes(_) => json!(v.to_string()),
        MetaValue::List(items) => items.iter().map(meta_json).collect(),
        MetaValue::Map(map) => metadata_json(map),
    }
}

fn metadata_json(m: &Metadata) -> Value {
    Value::Object(m.iter().map(|(k, v)| (k.clone(), meta_json(v))).collect())
}

/// A unit as a script is told it: in UCUM where it was understood, else as it was written.
fn unit_text(unit: &Unit) -> String {
    match unit.status {
        UcumStatus::Exact | UcumStatus::Mapped => unit.ucum.clone().unwrap_or_default(),
        _ => unit.raw.clone().unwrap_or_default(),
    }
}

/// The unit of a time base as a script is told it: seconds where it is a time and the file does
/// not say more, as the plots take it.
fn time_unit(tb: &TimeBase) -> String {
    match unit_text(&tb.unit) {
        unit if unit.is_empty() && tb.quantity == Quantity::Time => "s".to_owned(),
        unit => unit,
    }
}

/// How many seconds one of a unit of time is.
fn seconds(unit: &str) -> Option<f64> {
    let unit = Unit::from_raw(unit);
    if units::classify(&unit) != Some(Measure::Time) {
        return None;
    }
    units::base_factor(unit.ucum.as_deref()?)
}

// --- making it -----------------------------------------------------------------------------

/// Everything a job needs to make a result.
struct Request {
    id: FileId,
    stamp: u64,
    handle: Arc<DatasetHandle>,
    source: SeriesId,
    script: String,
    settings: Changed,
    /// What the script is told of the series.
    series: Map<String, Value>,
    /// The unit of the source's values, the one assigned to it by hand if there is one.
    unit: Unit,
    /// The result's dataset but for its samples, its unit and its time.
    blank: Dataset,
}

fn process_job(jobs: &Jobs, host: &Arc<super::python::Host>, config: Config, mut request: Request) {
    let host = host.clone();
    let stops = host.stops();
    jobs.spawn(move |send| {
        let (id, stamp) = (request.id, request.stamp);
        let result = (|| {
            let failed = |e: tsmodel::Error| Failure::new(e.to_string());
            let ds = request.handle.dataset();
            let tb = ds.series(request.source).and_then(|s| ds.time_base(s.time_base));
            let tb = tb.cloned().ok_or_else(|| Failure::new("the series is gone"))?;
            let values = request.handle.series(request.source).map_err(failed)?;
            let values = F64s::of(&values)
                .ok_or_else(|| Failure::new(format!("{} values are no numbers", values.dtype())))?;
            let time = request.handle.time(tb.id).map_err(failed)?;
            let series = std::mem::take(&mut request.series);
            let mut header = Map::new();
            header.insert("op".into(), json!("process"));
            header.insert("script".into(), json!(request.script));
            header.insert("settings".into(), json!(request.settings));
            header.insert("series".into(), Value::Object(series));
            let answer = match &time {
                TimeData::Uniform { start, step, .. } => {
                    header.insert("time".into(), json!({"start": start, "step": step}));
                    host.call(&config, stops, &header, &[&values])
                }
                TimeData::Explicit(t) => host.call(&config, stops, &header, &[&values, t]),
            }?;
            dataset(request.blank.clone(), &request.unit, &tb, time, answer)
        })();
        send(Msg::Post { id, stamp, result });
    });
}

/// The result's dataset out of the script's answer, in memory. `tb` and `time` are the source's.
fn dataset(
    mut ds: Dataset,
    unit: &Unit,
    tb: &TimeBase,
    time: TimeData,
    answer: Message,
) -> Result<Arc<DatasetHandle>, Failure> {
    let text = |key: &str| answer.header.get(key).and_then(Value::as_str);
    let mut arrays = answer.arrays.into_iter();
    let values = arrays.next().ok_or_else(|| Failure::new("the script returned no values"))?;
    let len = values.len() as u64;
    // The unit the script was told is the source's, however the file spells it.
    let unit = match text("unit") {
        Some(u) if u != unit_text(unit) => Unit::from_raw(u),
        _ => unit.clone(),
    };
    let mut new = TimeBase { id: TimeBaseId(0), len, source: 0, original: None, ..tb.clone() };
    let time = match arrays.next() {
        None => {
            new.note = Some("that of the series it was made from".into());
            time
        }
        Some(mut times) => {
            new.name = "time".into();
            new.note = Some("given by the script".into());
            new.kind = TimeKind::Source;
            if let Some(given) = text("time_unit").filter(|u| !u.trim().is_empty()) {
                let from = seconds(given).ok_or_else(|| {
                    Failure::new(format!(
                        "the script returned values over {given:?}, which is no unit of time"
                    ))
                })?;
                // In the unit of the source's time, so that the two line up; in seconds where
                // that is none.
                let to = if tb.quantity == Quantity::Time { time_unit(tb) } else { String::new() };
                let (to, unit) = match seconds(&to) {
                    Some(factor) => (factor, Unit::from_raw(&to)),
                    None => (1.0, Unit::from_raw("s")),
                };
                if from != to {
                    times.iter_mut().for_each(|t| *t = *t * from / to);
                }
                if tb.quantity != Quantity::Time {
                    (new.quantity, new.confidence) = (Quantity::Time, Confidence::Certain);
                }
                new.unit = unit;
            }
            TimeData::Explicit(F64s::from(times))
        }
    };
    let times = match &time {
        TimeData::Uniform { start, step, .. } => {
            new.kind = TimeKind::Uniform { start: *start, step: *step };
            None
        }
        TimeData::Explicit(t) => {
            new.kind = TimeKind::Source;
            Some(t.clone())
        }
    };
    ds.time_bases[0] = new;
    ds.series[0].len = len;
    ds.series[0].unit = unit;
    DatasetHandle::in_memory(ds, vec![Values::from(Data::F64(values))], vec![times])
        .map_err(|e| Failure::new(e.to_string()))
}

/// Read the scripts in the folder, with a process started for it.
fn describe_job(jobs: &Jobs, host: &Arc<super::python::Host>, config: Config, stamp: u64) {
    let host = host.clone();
    let stops = host.stops();
    jobs.spawn(move |send| {
        let mut header = Map::new();
        header.insert("op".into(), json!("describe"));
        let result = host.call(&config, stops, &header, &[]).map(|m| {
            let scripts = m.header.get("scripts").and_then(Value::as_array);
            scripts.map(|s| s.iter().filter_map(Script::from_json).collect()).unwrap_or_default()
        });
        send(Msg::Scripts { stamp, result });
    });
}

/// See which Python a setting names and whether it has numpy, in a process of its own.
pub fn check_job(jobs: &Jobs, config: Config, stopper: Stopper) {
    jobs.spawn(move |send| {
        let python = config.python.clone();
        let stops = stopper.stops();
        let result = Python::new(config, stopper).hello(stops);
        send(Msg::Python { python, result });
    });
}

// --- in the app ------------------------------------------------------------------------------

impl App {
    pub fn result(&self, id: FileId) -> Option<&Derived> {
        self.post.results.iter().find(|d| d.id == id)
    }

    fn result_mut(&mut self, id: FileId) -> Option<&mut Derived> {
        self.post.results.iter_mut().find(|d| d.id == id)
    }

    /// The file a result was made from in the end; a file is its own.
    pub fn root(&self, id: FileId) -> FileId {
        self.root_series(SeriesKey { file: id, series: SeriesId(0) }).file
    }

    /// The series of a file a result was made from in the end.
    pub fn root_series(&self, mut key: SeriesKey) -> SeriesKey {
        while let Some(d) = self.result(key.file) {
            key = d.source;
        }
        key
    }

    /// `id`, a file's or a result's, and every result made from it, directly or not.
    pub fn with_results(&self, id: FileId) -> HashSet<FileId> {
        let mut ids = HashSet::from([id]);
        // A result comes after what it was made from.
        for d in &self.post.results {
            if ids.contains(&d.source.file) {
                ids.insert(d.id);
            }
        }
        ids
    }

    /// Read the scripts unless they are read, or being read; and again if the folder changed.
    pub fn want_scripts(&mut self) {
        let read = match self.post.registry {
            Registry::Unknown => true,
            Registry::Loading => false,
            Registry::Loaded(_) | Registry::Failed(_) => {
                super::look(&self.settings.post.folder()) != self.post.seen
            }
        };
        if read {
            self.read_scripts();
        }
    }

    /// Read the scripts, in a Python started afresh; what they made is made again after.
    pub fn read_scripts(&mut self) {
        self.post.host.stop();
        for d in &mut self.post.results {
            if d.running.take().is_some() {
                d.stale = true;
            }
        }
        let config = self.settings.post.config();
        self.post.seen = super::look(&config.folder);
        self.post.registry = Registry::Loading;
        self.post.stamp += 1;
        describe_job(&self.jobs, &self.post.host, config, self.post.stamp);
    }

    /// The settings name another Python or folder.
    pub(crate) fn post_settings_changed(&mut self) {
        if self.post.registry != Registry::Unknown {
            self.read_scripts();
        }
    }

    pub(crate) fn scripts_read(&mut self, stamp: u64, read: Result<Vec<Script>, Failure>) {
        if stamp != self.post.stamp || self.post.registry != Registry::Loading {
            return;
        }
        match read {
            Ok(scripts) => {
                for d in &mut self.post.results {
                    let failure = match scripts.iter().find(|s| s.key == d.script) {
                        None => {
                            Failure::new(format!("there is no script {}.py any more", d.script))
                        }
                        Some(Script { error: Some(e), .. }) => e.clone(),
                        Some(script) => {
                            d.name = script.name.clone();
                            d.settings.retain(|k, v| {
                                let setting = script.settings.iter().find(|s| s.name == *k);
                                setting.is_some_and(|s| s.takes(v) && s.default != *v)
                            });
                            d.spoil();
                            continue;
                        }
                    };
                    d.fail(failure);
                }
                self.post.known.clone_from(&scripts);
                self.post.registry = Registry::Loaded(scripts);
            }
            Err(failure) => {
                if failure != Failure::stopped() {
                    self.notify(format!("Post processing: {}", failure.text), true);
                }
                self.post.registry = Registry::Failed(failure);
            }
        }
        self.generation += 1;
    }

    /// Make a new series of `source` with a script, its settings at their defaults; its key.
    pub fn add_result(&mut self, source: SeriesKey, script: &str) -> Option<SeriesKey> {
        let script = self.post.script(script).filter(|s| s.error.is_none())?.clone();
        let ds = self.dataset(source.file)?;
        ds.series(source.series).filter(|s| s.dtype.is_plottable())?;
        let blank = blank(ds.origin.clone(), ds.start_time_ns, "");
        let id = self.new_id();
        self.post.results.push(Derived {
            id,
            source,
            script: script.key,
            name: script.name,
            settings: Changed::new(),
            handle: None,
            dataset: Arc::new(blank),
            failure: None,
            running: None,
            stale: true,
            since: Instant::now(),
        });
        self.generation += 1;
        self.name_result(id);
        self.result(id).map(Derived::key)
    }

    /// What Python is doing, in words, if it is doing anything.
    pub fn python_does(&self) -> Option<String> {
        if self.post.registry == Registry::Loading {
            return Some("Reading the scripts…".to_owned());
        }
        let d = self.post.results.iter().find(|d| d.running.is_some())?;
        let source = self.info(d.source).map(|s| s.name.as_str()).unwrap_or_default();
        Some(format!("Running {} on {source}…", d.name))
    }

    /// Change a setting of a result's script, or with None all of them to their defaults.
    pub(crate) fn set_result(&mut self, id: FileId, change: Option<(String, Value)>) {
        let Some(d) = self.result(id) else { return };
        let mut settings = d.settings.clone();
        match change {
            None => settings.clear(),
            Some((name, value)) => {
                let script = self.post.script(&d.script);
                let setting = script.and_then(|s| s.settings.iter().find(|s| s.name == name));
                match setting {
                    Some(s) if !s.takes(&value) => return,
                    Some(s) if s.default == value => {
                        settings.remove(&name);
                    }
                    Some(_) => {
                        settings.insert(name, value);
                    }
                    None => return,
                }
            }
        }
        if settings == d.settings {
            return;
        }
        let d = self.result_mut(id).expect("there above");
        d.settings = settings;
        d.spoil();
        self.generation += 1;
    }

    /// Make a result again, though nothing it depends on changed.
    pub(crate) fn run_result(&mut self, id: FileId) {
        if let Some(d) = self.result_mut(id) {
            d.spoil();
        }
    }

    /// Stop the script that runs; what waits for it has to be asked for again.
    pub(crate) fn stop_scripts(&mut self) {
        self.post.host.stop();
        for d in self.post.results.iter_mut().filter(|d| d.busy()) {
            d.fail(Failure::stopped());
        }
        self.generation += 1;
    }

    /// The series with this time, or this one series, are not what they were: what was made
    /// from them is made again.
    pub(crate) fn spoil_results(&mut self, changed: impl Fn(SeriesKey) -> bool) {
        for d in self.post.results.iter_mut().filter(|d| changed(d.source)) {
            d.spoil();
        }
    }

    /// Call a result's series after its source, the script and its settings; the dataset of a
    /// result of that name, without samples. One that has a result keeps its name until there
    /// is the new one.
    fn name_result(&mut self, id: FileId) -> Option<Dataset> {
        let d = self.result(id)?;
        let source = self.info(d.source).map_or_else(String::new, |s| s.name.clone());
        let name = format!("{source} › {}", d.label());
        let mut ds = (*d.dataset).clone();
        ds.series[0].name = name;
        let d = self.result_mut(id)?;
        if d.handle.is_none() {
            d.dataset = Arc::new(ds.clone());
        }
        Some(nothing(&ds))
    }

    /// What a script is told of a series: what the file says of it, or of the one it was made
    /// from.
    fn told(&self, key: SeriesKey) -> Map<String, Value> {
        let root = self.root_series(key);
        let mut out = Map::new();
        let mut put = |k: &str, v: Value| out.insert(k.to_owned(), v);
        put("unit", json!(unit_text(&self.unit_of(key))));
        let name = self.info(key).map(|s| s.name.as_str());
        put("name", json!(name.unwrap_or_default()));
        put("file", json!(self.file(root.file).map(|f| f.name()).unwrap_or_default()));
        let ds = self.dataset(root.file);
        let start = ds.and_then(|d| d.start_time_ns);
        put("start_time", json!(start.map(|ns| ns as f64 * 1e-9)));
        let info = self.info(root);
        put("comment", json!(info.and_then(|s| s.comment.as_deref()).unwrap_or_default()));
        put("metadata", info.map_or(json!({}), |s| metadata_json(&s.metadata)));
        let mut groups = Vec::new();
        let mut group = info.and_then(|s| s.group);
        while let Some(g) = group.and_then(|g| ds?.group(g)) {
            groups.insert(0, g.name.clone());
            group = g.parent;
        }
        put("groups", json!(groups));
        let own = self.dataset(key.file);
        let tb = own.and_then(|d| d.time_base(d.series(key.series)?.time_base));
        put("time_unit", json!(tb.map(time_unit).unwrap_or_default()));
        out
    }

    /// Ask Python for the results that have to be made, each once what it is made from is.
    pub(crate) fn make_results(&mut self) {
        if self.post.registry == Registry::Loading {
            return; // the scripts may not be what they were
        }
        let stale: Vec<FileId> = self
            .post
            .results
            .iter()
            .filter(|d| d.stale && d.running.is_none())
            .map(|d| d.id)
            .collect();
        for id in stale {
            let Some(d) = self.result(id) else { continue };
            let source = d.source;
            if self.result(source.file).is_some_and(Derived::busy) {
                continue;
            }
            let Some(handle) = self.handle_of(source.file) else {
                self.made(id, None, Err(Failure::new("what it is made from is not there")));
                continue;
            };
            let (script, settings) = (d.script.clone(), d.settings.clone());
            let series = self.told(source);
            let unit = self.unit_of(source).into_owned();
            let Some(blank) = self.name_result(id) else { continue };
            self.post.stamp += 1;
            let stamp = self.post.stamp;
            let request = Request {
                id,
                stamp,
                handle,
                source: source.series,
                script,
                settings,
                series,
                unit,
                blank,
            };
            let d = self.result_mut(id).expect("there above");
            (d.stale, d.running) = (false, Some(stamp));
            process_job(&self.jobs, &self.post.host, self.settings.post.config(), request);
        }
    }

    /// Take in a result, or why there is none. `stamp` is the request it answers.
    pub(crate) fn made(
        &mut self,
        id: FileId,
        stamp: Option<u64>,
        made: Result<Arc<DatasetHandle>, Failure>,
    ) {
        let Some(d) = self.result_mut(id) else { return };
        if d.running != stamp {
            return; // asked for anew since
        }
        let key = d.key();
        let failed = match made {
            Ok(handle) => {
                d.running = None;
                d.dataset = handle.dataset();
                d.handle = Some(handle);
                d.failure = None;
                None
            }
            Err(failure) => {
                let stale = d.stale && stamp.is_some();
                let new = d.failure.as_ref() != Some(&failure);
                d.fail(failure.clone());
                // Changed meanwhile: it is made again with what it was changed to.
                d.stale = stale;
                self.name_result(id);
                let say = new && stamp.is_some() && failure != Failure::stopped();
                say.then_some(failure.text)
            }
        };
        if let Some(text) = failed {
            let name = self.info(key).map_or_else(String::new, |s| s.name.clone());
            self.notify(format!("{name}: {text}"), true);
        }
        // Its plot keeps its line until the new one is there.
        if matches!(self.data.get(&key), Some(SeriesData::Ready(_))) && self.handle_of(id).is_some()
        {
            self.request(key, false);
        } else {
            self.data.remove(&key);
        }
        self.spoil_results(|k| k.file == id);
        self.generation += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dataset of a script's answer to a series of three samples over `tb`.
    fn result(
        tb: TimeBase,
        arrays: Vec<Vec<f64>>,
        header: Value,
    ) -> Result<Arc<DatasetHandle>, Failure> {
        let origin = Origin {
            path: "x".into(),
            format: String::new(),
            format_version: None,
            size: 0,
            modified: None,
        };
        let blank = blank(origin, None, "speed › Twice");
        let time = TimeData::Uniform { start: 1.0, step: 0.5, len: 3 };
        let unit = Unit::from_raw("km/h");
        let header = header.as_object().unwrap().clone();
        dataset(blank, &unit, &tb, time, Message { header, arrays })
    }

    fn seconds_base(unit: &str) -> TimeBase {
        let mut tb = TimeBase::uniform(TimeBaseId(4), "t", 3, 1.0, 0.5);
        tb.unit = Unit::from_raw(unit);
        tb
    }

    #[test]
    fn a_result_without_a_time_has_its_source_s() {
        let h = result(seconds_base("s"), vec![vec![2.0, 4.0, 6.0]], json!({})).unwrap();
        let ds = h.dataset();
        assert_eq!(ds.validate(), Ok(()));
        assert_eq!(ds.series[0].name, "speed › Twice");
        assert_eq!(ds.series[0].unit, Unit::from_raw("km/h"));
        let time = h.time_of(SeriesId(0)).unwrap();
        assert_eq!(time, TimeData::Uniform { start: 1.0, step: 0.5, len: 3 });
        // The unit it was told comes back as the file spelt it, another one as it is.
        let h = result(seconds_base("s"), vec![vec![0.0; 3]], json!({"unit": "m/s2"})).unwrap();
        let unit = &h.dataset().series[0].unit;
        assert_eq!(units::classify(unit), Some(Measure::Acceleration));
    }

    #[test]
    fn a_time_of_its_own_is_in_the_unit_of_its_source_s() {
        let times = |source: &str, given: Value| -> Result<(Vec<f64>, String), Failure> {
            let arrays = vec![vec![1.0, 2.0], vec![0.0, 2000.0]];
            let h = result(seconds_base(source), arrays, given)?;
            let ds = h.dataset();
            assert_eq!(ds.validate(), Ok(()));
            Ok((h.time_of(SeriesId(0)).unwrap().to_vec(), ds.time_bases[0].unit.label().to_owned()))
        };
        let same = Ok((vec![0.0, 2000.0], "s".to_owned()));
        assert_eq!(times("s", json!({})), same);
        assert_eq!(times("s", json!({"time_unit": "s"})), same);
        assert_eq!(times("s", json!({"time_unit": "ms"})), Ok((vec![0.0, 2.0], "s".into())));
        assert_eq!(times("ms", json!({"time_unit": "ms"})), Ok((vec![0.0, 2000.0], "ms".into())));
        assert_eq!(times("ms", json!({"time_unit": "s"})), Ok((vec![0.0, 2e6], "ms".into())));
        for no_time in ["Hz", "m", "nonsense"] {
            let failed = times("s", json!({"time_unit": no_time})).unwrap_err();
            assert!(failed.text.contains("no unit of time"), "{no_time}: {failed:?}");
        }
    }

    #[test]
    fn a_script_can_give_a_time_to_a_series_without_one() {
        let index = TimeBase::index(TimeBaseId(0), "row", 3, "no time");
        assert_eq!(time_unit(&index), "");
        let arrays = || vec![vec![1.0, 2.0], vec![0.0, 0.1]];
        let h = result(index.clone(), arrays(), json!({"time_unit": "s"})).unwrap();
        let tb = h.dataset().time_bases[0].clone();
        assert_eq!((tb.quantity, tb.confidence), (Quantity::Time, Confidence::Certain));
        // Without a unit it is what it was: numbers of samples, still to be looked at.
        let h = result(index, arrays(), json!({})).unwrap();
        let tb = h.dataset().time_bases[0].clone();
        assert_eq!((tb.quantity, tb.confidence), (Quantity::Index, Confidence::Unknown));
    }
}
