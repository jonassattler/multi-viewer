//! What the scripts made, in the app: which results have to be made again and which of them are
//! worth it, the request to Python for one after the other, and what becomes of its answer.
//! [`super::made`] has what a result is, [`super::asked`] what a script is told.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use tsmodel::{
    Dataset, DatasetHandle, GroupId, Quantity, SeriesId, SeriesInfo, TimeBase, TimeBaseId, Unit,
};

use super::asked::{is_in, Asked, File};
use super::chosen::list_of;
use super::made::{
    self, blank, nothing, time_unit, unit_text, Analysis, Highlight, Kpi, Made, Output,
};
use super::place::Placed;
use super::python::{Config, Python, Stopper};
use super::{
    file_of, shown, spoken, Changed, Failure, Input, Kind, Registry, Script, ScriptKind, Setting,
    Translations, ValueKind,
};
use crate::app::{App, LineColour, SeriesData};
use crate::files::{FileId, Jobs, Msg, SeriesKey};
use crate::geo::PathKey;
use crate::i18n::{self, Lang, Spoken};
use crate::names::Named;
use crate::tr;

/// How long a result may take to be made again before its row says so: less, and the row would
/// flicker while a setting is dragged.
const PATIENCE: Duration = Duration::from_millis(300);
/// How long the time window has to stay as it is before what is made of it is made again.
const STILL: Duration = Duration::from_millis(250);

/// What a script is run on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MadeOf {
    /// A series of a file, or what another script made.
    Series(SeriesKey),
    /// A group of a file with all that is in it, or all of a file: only KPIs and highlights are of
    /// those.
    Group(FileId, GroupId),
    File(FileId),
}

impl From<SeriesKey> for MadeOf {
    fn from(key: SeriesKey) -> MadeOf {
        MadeOf::Series(key)
    }
}

impl MadeOf {
    /// The file it is in, or the result it is.
    pub fn file(self) -> FileId {
        match self {
            MadeOf::Series(key) => key.file,
            MadeOf::Group(file, _) | MadeOf::File(file) => file,
        }
    }

    pub fn series(self) -> Option<SeriesKey> {
        match self {
            MadeOf::Series(key) => Some(key),
            _ => None,
        }
    }
}

/// Of which times an analysis is made, or KPIs are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Range {
    #[default]
    Whole,
    /// Those the plots of the Time Series tab show: it is made again when those change.
    Window,
    /// From one time of the source to another, whatever the plots show.
    Times([f64; 2]),
}

impl Range {
    pub fn label(self) -> &'static str {
        match self {
            Range::Whole => tr!("post-range-whole"),
            Range::Window => tr!("post-range-window"),
            Range::Times(_) => tr!("post-range-times"),
        }
    }
}

/// Two times as they are written, with what is between them.
pub fn span([a, b]: [f64; 2], only_seconds: bool) -> String {
    let time = |t| crate::text::time(t, only_seconds);
    format!("{} – {}", time(a), time(b))
}

/// What a script is to make: what is asked for when a result is added.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub source: MadeOf,
    /// The script's key.
    pub script: String,
    /// What is set, where that is not the default.
    pub settings: Changed,
    pub range: Range,
    /// What it is called, if not by the script.
    pub alias: String,
}

impl Order {
    /// That of a script with its settings as they are.
    pub fn new(source: impl Into<MadeOf>, script: &str) -> Order {
        let settings = Changed::new();
        let (script, alias) = (script.to_owned(), String::new());
        Order { source: source.into(), script, settings, range: Range::Whole, alias }
    }
}

/// What a script makes of a series or of an analysis, or of a group or a file.
#[derive(Clone)]
pub struct Derived {
    /// Its id, out of the same numbers as the files'.
    pub id: FileId,
    pub source: MadeOf,
    /// The script's key, and its name and what can be set of it when it was last read.
    pub script: String,
    pub name: Spoken,
    declared: Arc<[Setting]>,
    pub kind: ScriptKind,
    /// What the script says of the AI it was written by, if it was.
    pub ai: Option<String>,
    pub settings: Changed,
    pub range: Range,
    /// The result, once there is one; gone while the script fails.
    pub handle: Option<Arc<DatasetHandle>>,
    /// The result's dataset, or one that has its name and no samples.
    pub dataset: Arc<Dataset>,
    pub output: Output,
    pub failure: Option<Failure>,
    /// Where it is in the tree, if it was dragged there.
    pub placed: Placed,
    /// Whether highlights are shown, and whether on every plot over time.
    pub shown: bool,
    pub attach: bool,
    /// The script as it was when it was made, the times it was made of where they are limited,
    /// and the alias it gave.
    version: String,
    window: Option<[f64; 2]>,
    alias: Option<Spoken>,
    /// Whether the script can look at the whole file, and the result with that depends on it.
    reads_file: bool,
    /// The number of the request Python works on for it, and of the last one it is from.
    running: Option<u64>,
    stamp: u64,
    /// Whether it has to be made again: something it depends on changed; and whether anybody
    /// looks at it, without which it waits.
    stale: bool,
    wanted: bool,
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
        (self.stale && self.wanted) || self.running.is_some()
    }

    /// Its script has another key now, and is the same.
    pub(crate) fn renamed(&mut self, from: &str, to: &str) {
        if self.script == from {
            self.script = to.to_owned();
        }
    }

    /// Whether its row is to say that it is being made.
    pub fn keeps_waiting(&self) -> bool {
        self.busy() && (self.handle.is_none() || self.since.elapsed() > PATIENCE)
    }

    /// Another number whenever what it is was made again.
    pub(super) fn made(&self) -> u64 {
        self.stamp
    }

    /// Whether Python is at it now, and not at another it waits for.
    pub fn runs(&self) -> bool {
        self.running.is_some()
    }

    /// Its name below its source: the script's, and the settings that are not the default.
    pub fn label(&self) -> String {
        self.told(match self.range {
            Range::Times(times) => span(times, false),
            _ => tr!("post-time-window").to_owned(),
        })
    }

    /// The same under its plot, with the times it is of, if those are not all.
    pub fn caption(&self, only_seconds: bool) -> String {
        self.told(match (self.range, self.window) {
            (Range::Times(times), _) | (_, Some(times)) => span(times, only_seconds),
            _ => tr!("post-time-window").to_owned(),
        })
    }

    fn told(&self, window: String) -> String {
        let told = |(k, v): (&String, &Value)| {
            let setting = self.declared.iter().find(|s| s.name == *k);
            setting.map_or_else(|| format!("{} = {}", spoken(k), shown(v)), |s| s.told(v))
        };
        let mut set: Vec<String> = self.settings.iter().map(told).collect();
        if self.range != Range::Whole {
            set.push(window);
        }
        if set.is_empty() {
            return self.name.to_string();
        }
        format!("{} ({})", self.name, set.join(i18n::between()))
    }

    /// What an analysis made, once it did.
    pub fn analysis(&self) -> Option<&Arc<Analysis>> {
        match &self.output {
            Output::Analysis(a) => Some(a),
            _ => None,
        }
    }

    pub fn highlights(&self) -> &[Highlight] {
        match &self.output {
            Output::Highlights(all, _) => all,
            _ => &[],
        }
    }

    /// The colours that the script gives its highlights, each once: None stands for that of the
    /// result, which those have that it says nothing of. Nothing if it leaves all to the viewer.
    pub fn colours(&self) -> &[Option<LineColour>] {
        match &self.output {
            Output::Highlights(_, colours) => colours,
            _ => &[],
        }
    }

    /// The KPIs, once there are any.
    pub fn kpis(&self) -> Option<&Arc<[Kpi]>> {
        match &self.output {
            Output::Kpis(all) => Some(all),
            _ => None,
        }
    }

    pub(crate) fn all_highlights(&self) -> Option<&Arc<[Highlight]>> {
        match &self.output {
            Output::Highlights(all, _) => Some(all),
            _ => None,
        }
    }

    /// Whether these are highlights that are attached to time.
    pub fn attached(&self) -> bool {
        self.kind == ScriptKind::Highlight && self.attach
    }

    /// The times it was made of, if not of all.
    pub fn window(&self) -> Option<[f64; 2]> {
        self.window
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
        self.output = Output::Series;
        self.dataset = Arc::new(nothing(&self.dataset));
        self.failure = Some(failure);
    }

    /// Whether both are the same result, asked for in the same way and shown so.
    pub(crate) fn same(&self, other: &Derived) -> bool {
        (self.id, self.range, self.shown, self.attach, self.placed)
            == (other.id, other.range, other.shown, other.attach, other.placed)
            && self.settings == other.settings
    }

    /// The series of the file that settings name, one or several each.
    fn channels(&self) -> impl Iterator<Item = SeriesId> + '_ {
        let listed = self.settings.values().filter_map(list_of).flatten();
        let named = self.settings.values().filter_map(super::channel_of);
        named.chain(listed.filter_map(|one| one.series))
    }
}

// --- making it -----------------------------------------------------------------------------

/// Everything a job needs to make a result.
struct Request {
    id: FileId,
    stamp: u64,
    kind: ScriptKind,
    header: Map<String, Value>,
    asked: Asked,
    source: made::Source,
    /// The result's dataset but for its samples, its unit and its time.
    blank: Dataset,
    /// What the script has in other languages.
    words: Translations,
}

fn process_job(jobs: &Jobs, host: &Arc<super::python::Host>, config: Config, request: Request) {
    let host = host.clone();
    let stops = host.stops();
    let (id, stamp) = (request.id, request.stamp);
    let failed = move |why: String, send: &dyn Fn(Msg)| {
        send(Msg::Post { id, stamp, result: Err(Failure::new(why)) });
    };
    jobs.spawn_or(failed, move |send| {
        let Request { id, stamp, kind, header, mut asked, source, blank, words } = request;
        let result = host.call(&config, stops, &header, &mut asked).and_then(|answer| {
            let time = || {
                let source = asked.source.ok_or_else(|| Failure::new(tr!("post-no-time")))?;
                asked.handle.time_of(source).map_err(|e| Failure::new(e.to_string()))
            };
            made::result(kind, blank, &source, &words, time, answer)
        });
        send(Msg::Post { id, stamp, result });
    });
}

/// Read what the scripts in the folder declare.
fn describe_job(jobs: &Jobs, host: &Arc<super::python::Host>, config: Config, stamp: u64) {
    let host = host.clone();
    let stops = host.stops();
    let failed = move |why: String, send: &dyn Fn(Msg)| {
        send(Msg::Scripts { stamp, result: Err(Failure::new(why)) });
    };
    jobs.spawn_or(failed, move |send| {
        let result = host.describe(&config, stops).map(|m| {
            let scripts = m.header.get("scripts").and_then(Value::as_array);
            let scripts = scripts.map(|s| s.iter().filter_map(Script::from_json).collect());
            let mut scripts: Vec<Script> = scripts.unwrap_or_default();
            super::tell_apart(&mut scripts);
            scripts
        });
        send(Msg::Scripts { stamp, result });
    });
}

/// See which Python a setting names and whether it has numpy, in a process of its own.
pub fn check_job(jobs: &Jobs, config: Config, stopper: Stopper) {
    let python = config.python.clone();
    let failed = move |why: String, send: &dyn Fn(Msg)| {
        send(Msg::Python { python, result: Err(Failure::new(why)) });
    };
    jobs.spawn_or(failed, move |send| {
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

    /// What a result is, where a series is one.
    pub fn kind_of(&self, key: SeriesKey) -> ScriptKind {
        self.result(key.file).map_or(ScriptKind::TimeSeries, |d| d.kind)
    }

    /// What there is to run a script on; None where nothing can be made of it.
    pub(crate) fn input_of(&self, source: MadeOf) -> Option<Input> {
        match source {
            MadeOf::Series(key) => match self.kind_of(key) {
                ScriptKind::TimeSeries => Some(Input::Series),
                ScriptKind::Analysis => Some(Input::Analysis),
                ScriptKind::Highlight | ScriptKind::Kpi => None,
            },
            MadeOf::Group(..) => Some(Input::Group),
            MadeOf::File(_) => Some(Input::File),
        }
    }

    /// The file a result was made from in the end; a file is its own.
    pub fn root(&self, mut id: FileId) -> FileId {
        while let Some(d) = self.result(id) {
            id = d.source.file();
        }
        id
    }

    /// What of a file something was made from in the end.
    pub fn root_of(&self, mut source: MadeOf) -> MadeOf {
        while let Some(d) = self.result(source.file()) {
            source = d.source;
        }
        source
    }

    /// The series of a file a result was made from in the end; None if that was no series.
    pub fn root_series(&self, key: SeriesKey) -> Option<SeriesKey> {
        self.root_of(key.into()).series()
    }

    /// The groups something is in, the outermost first: those of what it was made from in the
    /// end, with the group itself where it is one.
    pub fn groups_of(&self, source: MadeOf) -> Vec<&str> {
        let root = self.root_of(source);
        let group = match root {
            MadeOf::Series(key) => self.info(key).and_then(|s| s.group),
            MadeOf::Group(_, group) => Some(group),
            MadeOf::File(_) => None,
        };
        self.dataset(root.file()).map_or_else(Vec::new, |ds| crate::app::groups_to(ds, group))
    }

    /// What it is called where it is.
    pub(crate) fn plain_name(&self, source: MadeOf) -> String {
        match source {
            MadeOf::Series(key) => self.info(key).map_or_else(String::new, |s| s.name.clone()),
            MadeOf::Group(file, group) => {
                let group = self.dataset(file).and_then(|ds| ds.group(group));
                group.map_or_else(String::new, |g| g.name.clone())
            }
            MadeOf::File(file) => self.file(file).map_or_else(String::new, |f| f.name()),
        }
    }

    /// `id`, a file's or a result's, and every result made from it, directly or not.
    pub fn with_results(&self, id: FileId) -> HashSet<FileId> {
        let mut ids = HashSet::from([id]);
        // A result comes after what it was made from.
        for d in &self.post.results {
            if ids.contains(&d.source.file()) {
                ids.insert(d.id);
            }
        }
        ids
    }

    /// What the scripts are run by, and where they are.
    pub(crate) fn scripts_config(&self) -> Config {
        self.settings.post.config(self.settings.ai.drafts())
    }

    /// The file of a script.
    pub fn script_file(&self, key: &str) -> std::path::PathBuf {
        let folder = match key.starts_with(super::DRAFT) {
            true => self.settings.ai.drafts(),
            false => self.settings.post.folder(),
        };
        folder.join(file_of(key))
    }

    /// Read the scripts unless they are read, or being read; and again if the folder changed.
    pub fn want_scripts(&mut self) {
        let read = match self.post.registry {
            Registry::Unknown => true,
            Registry::Loading => false,
            Registry::Loaded(_) | Registry::Failed(_) => {
                super::look(&self.scripts_config()) != self.post.seen
            }
        };
        if read {
            self.read_scripts();
        }
    }

    /// Read the scripts; what those made that were changed is made again after. Python goes on
    /// running, with all it has imported, unless it is at something: that may never end.
    pub fn read_scripts(&mut self) {
        if self.post.busy_now() {
            self.post.host.stop();
        }
        for d in &mut self.post.results {
            if d.running.take().is_some() {
                d.stale = true;
            }
        }
        let config = self.scripts_config();
        self.post.seen = super::look(&config);
        self.post.registry = Registry::Loading;
        self.post.stamp += 1;
        describe_job(&self.jobs, &self.post.host, config, self.post.stamp);
    }

    /// Save a draft of the AI's among the scripts, right in the folder of its kind, under its name
    /// there: with a number after it, if there is a script with that. Its results are of the script
    /// that it is then; its key.
    pub fn save_draft(&mut self, draft: &str) -> Result<String, String> {
        let from = self.script_file(draft);
        let failed = |path: &std::path::Path, e: std::io::Error| format!("{}: {e}", path.display());
        let text = std::fs::read(&from).map_err(|e| failed(&from, e))?;
        // Between the two there is the chat that it is of.
        let mut parts = super::bare(draft).split('/');
        let kind = parts.next().unwrap_or_default();
        let name = parts.next_back().ok_or_else(|| format!("{draft} is no script"))?;
        let mut number = 1;
        let key = loop {
            let key = match number {
                1 => format!("{kind}/{name}"),
                n => format!("{kind}/{name}_{n}"),
            };
            let to = self.script_file(&key);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| failed(parent, e))?;
            }
            match std::fs::File::create_new(&to) {
                Ok(mut file) => {
                    if let Err(e) = std::io::Write::write_all(&mut file, &text) {
                        // The half of a script is none.
                        let _ = std::fs::remove_file(&to);
                        return Err(failed(&to, e));
                    }
                    break key;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => number += 1,
                Err(e) => return Err(failed(&to, e)),
            }
        };
        // It is there: that the draft is left is no reason to say that it is not.
        let _ = std::fs::remove_file(&from);
        self.post.results.iter_mut().for_each(|d| d.renamed(draft, &key));
        self.ai.saved.insert(draft.to_owned(), key.clone());
        self.read_scripts();
        Ok(key)
    }

    /// Start Python afresh, for what was installed or changed outside the scripts folder, and
    /// make every result anew.
    pub(crate) fn restart_python(&mut self) {
        self.post.host.stop();
        self.post.host.forget_broken();
        self.post.results.iter_mut().for_each(Derived::spoil);
        self.read_scripts();
    }

    /// Read the scripts because the user wants it: also those that Python did not come back from.
    pub(crate) fn reload_scripts(&mut self) {
        self.post.host.forget_broken();
        self.read_scripts();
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
                        None => Failure::new(tr!("post-gone", file = file_of(&d.script))),
                        Some(Script { error: Some(e), .. }) => e.clone(),
                        Some(script) => {
                            d.name = script.name.clone();
                            d.declared = script.settings.clone();
                            d.ai = script.ai.clone();
                            let before = d.settings.len();
                            d.settings.retain(|k, v| {
                                let setting = script.settings.iter().find(|s| s.name == *k);
                                setting.is_some_and(|s| s.takes(v) && s.default != *v)
                            });
                            // One that failed may do better now: what it needs was installed.
                            let same = d.version == script.version && d.failure.is_none();
                            if !same || d.settings.len() != before {
                                d.spoil();
                            }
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
                    self.notify(tr!("post-failed", why = failure.text), true);
                }
                self.post.registry = Registry::Failed(failure);
            }
        }
        self.generation += 1;
    }

    /// Whether a script can run on something: on a series, on what an analysis made of one, or on what
    /// has a series in it. Which of them do is another matter.
    pub fn can_process(&self, source: impl Into<MadeOf>) -> bool {
        let source = source.into();
        let there = match source {
            MadeOf::Series(key) => self.info(key).is_some(),
            MadeOf::Group(file, group) => {
                let ds = self.dataset(file);
                ds.is_some_and(|ds| ds.series.iter().any(|s| is_in(ds, s, group)))
            }
            MadeOf::File(file) => {
                let ds = self.dataset(file).filter(|_| self.handle_of(file).is_some());
                ds.is_some_and(|ds| !ds.series.is_empty())
            }
        };
        there && self.input_of(source).is_some()
    }

    /// Whether there are values in something that a script takes.
    fn holds_for(&self, source: MadeOf, script: &Script) -> bool {
        let taken = |s: &SeriesInfo| script.holds.contains(&ValueKind::of(s.dtype));
        let Some(ds) = self.dataset(source.file()) else { return false };
        match source {
            MadeOf::Series(key) => ds.series(key.series).is_some_and(taken),
            MadeOf::Group(_, group) => ds.series.iter().any(|s| taken(s) && is_in(ds, s, group)),
            MadeOf::File(_) => ds.series.iter().any(taken),
        }
    }

    /// Whether a script can make something of this.
    pub fn takes(&self, script: &Script, source: MadeOf) -> bool {
        let input = self.input_of(source).is_some_and(|input| script.takes(input));
        input && self.holds_for(source, script)
    }

    /// The scripts that take something; and those that cannot be used, to say why. Not the drafts
    /// of the AI: they are among the scripts once the user saved them.
    pub fn scripts_for(&self, source: impl Into<MadeOf>) -> Vec<&Script> {
        let source = source.into();
        let mut held = std::collections::HashMap::new();
        let mut holds = |s: &Script| {
            // Of a large file it is found out once for all that take the same.
            let of = s.holds.iter().fold(0u8, |all, of| all | 1 << *of as u8);
            *held.entry(of).or_insert_with(|| self.holds_for(source, s))
        };
        let Some(input) = self.input_of(source) else { return Vec::new() };
        self.post.saved().filter(|s| s.takes(input) && holds(s)).collect()
    }

    /// Whether what a script of this kind makes of something can be of the time window alone.
    pub fn can_be_limited(&self, kind: ScriptKind, source: MadeOf) -> bool {
        match kind {
            ScriptKind::Analysis | ScriptKind::Highlight => self.is_over_time(source),
            ScriptKind::Kpi => true,
            ScriptKind::TimeSeries => false,
        }
    }

    /// Whether what is found in something is at some time: in all but what an analysis made.
    pub fn is_over_time(&self, source: MadeOf) -> bool {
        self.input_of(source).is_some_and(|input| input != Input::Analysis)
    }

    /// Whether a series is the one a script was run on, or over time and in the group or the file it
    /// was run on, or made from one that is.
    pub(crate) fn is_within(&self, key: SeriesKey, of: MadeOf) -> bool {
        if let MadeOf::Series(source) = of {
            return key == source;
        }
        self.kind_of(key) == ScriptKind::TimeSeries && self.is_from(key, of)
    }

    /// Whether a series is in a group or a file, or was made from something that is, or from that
    /// itself.
    pub(crate) fn is_from(&self, key: SeriesKey, of: MadeOf) -> bool {
        let root = self.root_of(key.into());
        let Some(ds) = self.dataset(of.file()).filter(|_| root.file() == of.file()) else {
            return false;
        };
        let group = match of {
            MadeOf::Series(_) => return root == of,
            MadeOf::Group(_, group) => group,
            MadeOf::File(_) => return true,
        };
        match root {
            MadeOf::Series(key) => ds.series(key.series).is_some_and(|s| is_in(ds, s, group)),
            MadeOf::Group(_, id) => {
                let above = |g: &GroupId| ds.group(*g).and_then(|g| g.parent);
                std::iter::successors(Some(id), above).take(ds.groups.len()).any(|g| g == group)
            }
            MadeOf::File(_) => false,
        }
    }

    /// The series of numbers in a group or a file, but for its times.
    fn series_within(&self, of: MadeOf) -> impl Iterator<Item = &SeriesInfo> {
        let ds = self.dataset(of.file());
        let all = ds.into_iter().flat_map(|ds| ds.series.iter().map(move |s| (ds, s)));
        let inside = move |ds: &Dataset, s: &SeriesInfo| match of {
            MadeOf::Series(key) => s.id == key.series,
            MadeOf::Group(_, group) => is_in(ds, s, group),
            MadeOf::File(_) => true,
        };
        let numbers = |s: &SeriesInfo| s.dtype.is_plottable() && !s.is_master;
        all.filter(move |(ds, s)| numbers(s) && inside(ds, s)).map(|(_, s)| s)
    }

    /// The time that all series of a group or of a file have in common, if there is one. Those that
    /// have none, and are only numbered, do not count.
    pub fn common_time(&self, of: MadeOf) -> Option<TimeBaseId> {
        let ds = self.dataset(of.file())?;
        let timed = |base: &TimeBaseId| {
            ds.time_base(*base).is_some_and(|base| base.quantity == Quantity::Time)
        };
        let mut all = self.series_within(of).map(|s| s.time_base).filter(timed);
        let first = all.next()?;
        all.all(|base| base == first).then_some(first)
    }

    /// Whether some of a group or of a file was recorded on a path.
    pub(crate) fn was_on(&self, of: MadeOf, path: &PathKey) -> bool {
        let there = |s: &SeriesInfo| {
            self.position(path.file, s.time_base).is_some_and(|on| *on == path.channels)
        };
        of.file() == path.file && self.series_within(of).any(there)
    }

    /// The series of a source's file out of some that is the nearest to it: in the innermost of the
    /// groups it is in, and the first of those.
    pub(crate) fn nearest(
        &self,
        source: MadeOf,
        some: impl Iterator<Item = SeriesId>,
    ) -> Option<SeriesId> {
        let root = self.root_of(source);
        let ds = self.dataset(root.file())?;
        let up = |group: Option<GroupId>| {
            let above = |g: &GroupId| ds.group(*g).and_then(|g| g.parent);
            std::iter::successors(group, above).take(ds.groups.len())
        };
        let own: Vec<GroupId> = match root {
            MadeOf::Series(key) => up(ds.series(key.series)?.group).collect(),
            MadeOf::Group(_, group) => up(Some(group)).collect(),
            MadeOf::File(_) => Vec::new(),
        };
        // How far out the first group is that both are in; the file is the last one.
        let far = |id: &SeriesId| {
            let mut groups = up(ds.series(*id).and_then(|s| s.group));
            groups.find_map(|g| own.iter().position(|o| *o == g)).unwrap_or(own.len())
        };
        some.min_by_key(far)
    }

    /// The series of a source's file, but for itself, that a setting's search finds: that which is
    /// the nearest to it.
    pub(crate) fn channel_for(&self, source: MadeOf, of: &Setting, find: &str) -> Option<Value> {
        if find.trim().is_empty() {
            return None;
        }
        let root = self.root_of(source);
        let own = root.series().map(|key| key.series);
        let ds = self.dataset(root.file())?;
        let found = self.file_asked(root.file(), true)?.find(find, None).into_iter();
        let fits = |id: &SeriesId| ds.series(*id).is_some_and(|s| of.fits(s));
        let id = self.nearest(source, found.filter(|id| Some(*id) != own && fits(id)))?;
        Some(super::channel(id, &ds.series(id)?.name))
    }

    /// The series the settings of a script name before they are set: they are searched for.
    pub(crate) fn channels_for(&self, source: MadeOf, script: &Script) -> Changed {
        let named = script.settings.iter().filter_map(|s| match &s.kind {
            Kind::Channel(find) => Some((s.name.clone(), self.channel_for(source, s, find)?)),
            Kind::Channels => Some((s.name.clone(), self.first_listed(source, s)?)),
            _ => None,
        });
        named.collect()
    }

    /// What the settings of a result are once it is made in this way: those that are not the
    /// default, and the series that are searched for.
    pub(crate) fn settled(&self, order: &Order, script: &Script) -> Changed {
        let mut settings = self.channels_for(order.source, script);
        for (name, value) in &order.settings {
            let setting = script.settings.iter().find(|s| s.name == *name);
            let Some(s) = setting.filter(|s| s.takes(value)) else { continue };
            // No series at all is not what there is at first.
            if s.default != *value || s.kind == Kind::Channels {
                settings.insert(name.clone(), value.clone());
            }
        }
        settings
    }

    /// Have a script make something; the key of its series.
    pub fn add_result(&mut self, order: Order) -> Option<SeriesKey> {
        let script = self.post.script(&order.script).filter(|s| s.error.is_none())?.clone();
        let settings = self.settled(&order, &script);
        let Order { source, range, alias, .. } = order;
        let input = self.input_of(source)?;
        if !self.takes(&script, source) || !self.can_process(source) {
            return None;
        }
        let ds = self.dataset(source.file())?;
        let blank = blank(ds.origin.clone(), ds.start_time_ns, "");
        let limited = self.can_be_limited(script.kind, source);
        // What is found in all of a group is at the time that all of it has.
        let attach = match input {
            Input::Group | Input::File => script.attach || self.common_time(source).is_some(),
            _ => input == Input::Series && (script.attach || !self.has_plot(source)),
        };
        let id = self.new_id();
        self.post.results.push(Derived {
            id,
            source,
            script: script.key,
            name: script.name,
            declared: script.settings,
            ai: script.ai,
            kind: script.kind,
            settings,
            range: if limited { range } else { Range::Whole },
            handle: None,
            dataset: Arc::new(blank),
            output: Output::Series,
            failure: None,
            placed: Placed::default(),
            shown: true,
            attach,
            version: String::new(),
            window: None,
            alias: None,
            reads_file: script.dataset || source.series().is_none(),
            running: None,
            stamp: 0,
            stale: true,
            wanted: true,
            since: Instant::now(),
        });
        self.generation += 1;
        self.name_result(id);
        let key = self.result(id).map(Derived::key)?;
        if !alias.trim().is_empty() {
            self.aliases.set(Named::Series(key), alias.trim().to_owned());
        }
        Some(key)
    }

    /// What Python is doing, in words, if it is doing anything: `3 of 12 · Spectrum on speed ·
    /// importing scipy · 4 s`.
    pub fn python_does(&self) -> Option<String> {
        let doing = self.post.host.doing().map(|d| d.says()).unwrap_or_default();
        let mut parts = Vec::new();
        if self.post.registry == Registry::Loading {
            parts.push(tr!("post-doing-scripts").to_owned());
        } else {
            let d = self.post.results.iter().find(|d| d.running.is_some())?;
            let (done, all) = self.post.batch;
            if all > 1 {
                parts.push(tr!("post-doing-of", n = (done + 1).min(all), all = all));
            }
            parts.push(tr!("post-doing-on", script = d.name, source = self.plain_name(d.source)));
        }
        parts.push(doing);
        parts.retain(|p| !p.is_empty());
        Some(parts.join(" · "))
    }

    /// The results Python is still to make, in the order it makes them, the one it is at first.
    pub fn queue(&self) -> Vec<&Derived> {
        let mut all: Vec<&Derived> = self.post.results.iter().filter(|d| d.busy()).collect();
        all.sort_by_key(|d| d.running.is_none());
        all
    }

    /// Change a setting of a result's script, or with None all of them to their defaults.
    pub(crate) fn set_result(&mut self, id: FileId, change: Option<(String, Value)>) {
        let Some(d) = self.result(id) else { return };
        let script = self.post.script(&d.script);
        let mut settings = d.settings.clone();
        match change {
            None => {
                settings = script.map(|s| self.channels_for(d.source, s)).unwrap_or_default();
            }
            Some((name, value)) => {
                let setting = script.and_then(|s| s.settings.iter().find(|s| s.name == name));
                match setting {
                    Some(s) if !s.takes(&value) => return,
                    Some(s) if s.default == value && s.kind != Kind::Channels => {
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

    /// Make an analysis, highlights or KPIs of other times.
    pub(crate) fn set_range(&mut self, id: FileId, range: Range) {
        let limited = self.result(id).is_some_and(|d| self.can_be_limited(d.kind, d.source));
        let Some(d) = self.result_mut(id).filter(|d| limited && d.range != range) else { return };
        d.range = range;
        d.spoil();
        self.generation += 1;
    }

    pub(crate) fn show_highlights(&mut self, id: FileId, yes: bool) {
        if let Some(d) = self.result_mut(id).filter(|d| d.kind == ScriptKind::Highlight) {
            d.shown = yes;
        }
    }

    /// Whether something can be in a plot: a series is not whose values are no numbers.
    fn has_plot(&self, source: MadeOf) -> bool {
        source.series().is_none_or(|key| self.info(key).is_some_and(|s| s.dtype.is_plottable()))
    }

    /// Whether what is found in something can be shown on every plot over time, or on those of its
    /// source alone. What an analysis is over is no time, and a text has no plot.
    pub fn can_attach(&self, source: MadeOf) -> bool {
        self.is_over_time(source) && self.has_plot(source)
    }

    pub(crate) fn attach_highlights(&mut self, id: FileId, yes: bool) {
        let can = self.result(id).is_some_and(|d| self.can_attach(d.source));
        let found = self.result_mut(id).filter(|d| can && d.kind == ScriptKind::Highlight);
        if let Some(d) = found {
            d.attach = yes;
        }
    }

    /// Make a result again, though nothing it depends on changed.
    pub(crate) fn run_result(&mut self, id: FileId) {
        if let Some(d) = self.result_mut(id) {
            d.spoil();
        }
    }

    /// Have the results that were there once, each as it was then, and no others.
    pub(crate) fn restore_results(&mut self, then: &[Derived]) {
        let was = |id: FileId| then.iter().any(|d| d.id == id);
        let new = self.post.results.iter().map(|d| d.id).filter(|&id| !was(id));
        let new: HashSet<FileId> = new.collect();
        if !new.is_empty() {
            self.forget(&new);
        }
        let mut now = std::mem::take(&mut self.post.results);
        let mut there: HashSet<FileId> = self.files.iter().map(|f| f.id).collect();
        // Each comes after what it was made from, and is gone if that is.
        for was in then {
            if !there.contains(&was.source.file()) {
                continue;
            }
            there.insert(was.id);
            let is = now.iter().position(|d| d.id == was.id).map(|at| now.swap_remove(at));
            let asked = |d: &Derived| d.settings == was.settings && d.range == was.range;
            self.post.results.push(match is.filter(asked) {
                Some(d) => {
                    Derived { shown: was.shown, attach: was.attach, placed: was.placed, ..d }
                }
                // What it depends on may have changed since, and what it was at then is over.
                None => {
                    let since = Instant::now();
                    Derived { running: None, stale: true, since, ..was.clone() }
                }
            });
        }
        self.generation += 1;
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
        let roots: Vec<FileId> = self.post.results.iter().map(|d| self.root(d.id)).collect();
        let whole = |file: FileId| {
            let ds = self.dataset(file);
            let mut all = ds.into_iter().flat_map(|ds| &ds.series);
            all.any(|s| changed(SeriesKey { file, series: s.id }))
        };
        let spoilt: Vec<bool> = self
            .post
            .results
            .iter()
            .zip(roots)
            .map(|(d, file)| {
                d.source.series().is_some_and(&changed)
                    || d.channels().any(|series| changed(SeriesKey { file, series }))
                    || (d.reads_file && whole(file))
            })
            .collect();
        for (d, _) in self.post.results.iter_mut().zip(spoilt).filter(|(_, spoilt)| *spoilt) {
            d.spoil();
        }
    }

    /// The samples of files are not what they were: none that Python kept are used again.
    pub(crate) fn samples_changed(&mut self) {
        self.post.epoch += 1;
    }

    /// Call a result's series after its source, the script and its settings; the dataset of a
    /// result of that name, without samples. One that has a result keeps its name until there
    /// is the new one.
    fn name_result(&mut self, id: FileId) -> Option<Dataset> {
        let ds = self.named(id)?;
        let d = self.result_mut(id)?;
        if d.handle.is_none() {
            d.dataset = Arc::new(ds.clone());
        }
        Some(nothing(&ds))
    }

    /// A result's dataset, called as it would be now.
    fn named(&self, id: FileId) -> Option<Dataset> {
        let d = self.result(id)?;
        let mut ds = (*d.dataset).clone();
        ds.series[0].name = format!("{} › {}", self.plain_name(d.source), d.label());
        Some(ds)
    }

    /// Call the results in the language that is spoken now, which was another one before.
    pub(crate) fn rename_results(&mut self, before: Lang) {
        let ids: Vec<FileId> = self.post.results.iter().map(|d| d.id).collect();
        for id in ids {
            let named = self.named(id);
            let Some((d, named)) = self.result_mut(id).zip(named) else { continue };
            d.dataset = Arc::new(named);
            // What the script called it. One the user gave stays.
            let (of, alias) = (Named::Series(d.key()), d.alias.clone());
            let Some(alias) = alias.filter(|a| a.in_language(before) != a.as_str()) else {
                continue;
            };
            if self.aliases.typed(of) == alias.in_language(before) {
                self.aliases.set(of, alias.to_string());
            }
        }
    }

    /// A file as a script can ask for it, with the aliases of its series if that may be of all.
    fn file_asked(&self, id: FileId, all: bool) -> Option<File> {
        let file = self.file(id)?;
        let units = self.unit_overrides.iter().filter(|(k, _)| k.file == id);
        let aliases = |k: &SeriesKey| self.aliases.of(Named::Series(*k)).map(str::to_owned);
        let series = file.dataset.iter().filter(|_| all).flat_map(|ds| &ds.series);
        Some(File {
            handle: file.handle.clone()?,
            name: file.name(),
            units: units.map(|(k, u)| (k.series, u.clone())).collect(),
            aliases: series
                .filter_map(|s| Some((s.id, aliases(&SeriesKey { file: id, series: s.id })?)))
                .collect(),
        })
    }

    /// The times the plots show, in those of a series, or of a file as if none of its series was
    /// moved; None where all of them are to be taken.
    pub(super) fn window_of(&self, source: MadeOf) -> Option<[f64; 2]> {
        let [a, b] = self.pane.window()?;
        let offsets = self.file_offsets(self.pane.align_starts);
        let own = source.series().map_or(0.0, |key| self.transform(key).shift);
        let shift = own + offsets.get(&source.file()).copied().unwrap_or(0.0);
        Some([a - shift, b - shift])
    }

    /// By how much the series of a file are moved, for those that are.
    fn shifts_in(&self, file: FileId) -> Map<String, Value> {
        let moved = self.transforms.iter().filter(|(k, t)| k.file == file && t.shift != 0.0);
        moved.map(|(k, t)| (k.series.0.to_string(), json!(t.shift))).collect()
    }

    /// A series was moved: what was made of some of the times of all of its file is made again.
    pub(crate) fn series_moved(&mut self, file: FileId) {
        let of_all = |d: &&mut Derived| {
            let several = d.source.series().is_none() || d.channels().next().is_some();
            d.range != Range::Whole && several && d.source.file() == file
        };
        self.post.results.iter_mut().filter(of_all).for_each(Derived::spoil);
        self.post.extents.forget(file);
    }

    /// What the script of a result has in other languages.
    fn words_of(&self, d: &Derived) -> Translations {
        self.post.script(&d.script).map(|s| s.words.clone()).unwrap_or_default()
    }

    /// The times a result is to be made of now.
    fn times_for(&self, d: &Derived) -> Option<[f64; 2]> {
        match d.range {
            Range::Whole => None,
            Range::Window => self.window_of(d.source),
            Range::Times(times) => Some(times),
        }
    }

    /// What is asked of Python for a result, or why nothing can be.
    fn request_for(&mut self, id: FileId) -> Result<Request, Failure> {
        let gone = || Failure::new(tr!("post-source-gone"));
        let blank = self.name_result(id).ok_or_else(gone)?;
        let d = self.result(id).ok_or_else(gone)?;
        let all = d.reads_file || d.channels().next().is_some();
        let key = match d.source {
            MadeOf::Series(key) => key,
            of => {
                let file = self.file_asked(of.file(), all).ok_or_else(gone)?;
                return Ok(self.request_of_many(d, of, file, blank));
            }
        };
        let root = self.root_of(key.into());
        let handle = self.handle_of(key.file).ok_or_else(gone)?;
        let file = self.file_asked(root.file(), all).ok_or_else(gone)?;
        let ds = handle.dataset();
        let series = ds.series(key.series).ok_or_else(gone)?;
        let base = ds.time_base(series.time_base).cloned().ok_or_else(gone)?;
        let unit = self.unit_of(key).into_owned();

        // What the file says of the series at the root of it all, and of the source itself.
        let mut told = match root {
            MadeOf::Series(root) => file.told(&file.handle.dataset(), root.series),
            MadeOf::Group(_, group) => file.told_of(&file.handle.dataset(), Some(group)),
            MadeOf::File(_) => file.told_of(&file.handle.dataset(), None),
        };
        let mut put = |k: &str, v: Value| told.insert(k.to_owned(), v);
        put("name", json!(series.name));
        put("unit", json!(unit_text(&unit)));
        put("is_number", json!(series.dtype.is_plottable()));
        put("holds", json!(ValueKind::of(series.dtype).name()));
        put("time_unit", json!(time_unit(&base)));
        put("alias", json!(self.aliases.of(Named::Series(key)).unwrap_or_default()));
        let epoch = format!("{}.{}", root.file(), self.post.epoch);
        let token = match self.result(key.file) {
            Some(source) => format!("{}:{}", source.id, source.stamp),
            None => format!("{epoch}/{}", key.series.0),
        };
        put("token", json!(token));
        let analysis = self.result(key.file).and_then(Derived::analysis).cloned();
        if let Some(analysis) = &analysis {
            Asked::tell(analysis, &mut told);
        }
        let header = json!({
            "op": "process",
            "script": d.script,
            "settings": self.with_paths(d.source, &d.settings),
            "range": self.times_for(d),
            "shift": self.transform(key).shift,
            "shifts": self.shifts_in(root.file()),
            "epoch": epoch,
            "length": series.len,
            "source": told,
        });
        let Value::Object(header) = header else { unreachable!("made as an object") };
        Ok(Request {
            id,
            stamp: 0,
            kind: d.kind,
            header,
            asked: Asked {
                handle,
                source: Some(key.series),
                analysis,
                file,
                root: root.series().map(|root| root.series),
            },
            source: made::Source { unit, base },
            blank,
            words: self.words_of(d),
        })
    }

    /// The same for a group, or for all of a file.
    fn request_of_many(&self, d: &Derived, of: MadeOf, file: File, blank: Dataset) -> Request {
        let told = match of {
            MadeOf::Group(_, group) => json!({"kind": "group", "group": group.0, "token": ""}),
            _ => json!({"kind": "file", "token": ""}),
        };
        let header = json!({
            "op": "process",
            "script": d.script,
            "settings": self.with_paths(of, &d.settings),
            "range": self.times_for(d),
            "shifts": self.shifts_in(of.file()),
            "epoch": format!("{}.{}", of.file(), self.post.epoch),
            "length": 0,
            "source": told,
        });
        let Value::Object(header) = header else { unreachable!("made as an object") };
        let handle = file.handle.clone();
        // What a time series of it has its time in, if the script says no more: the time that all of
        // it has, or else that of the first series it was given.
        let ds = file.handle.dataset();
        let of_first = || ds.series(d.channels().next()?).map(|s| s.time_base);
        let base = self.common_time(of).or_else(of_first).and_then(|base| ds.time_base(base));
        let none = || TimeBase::uniform(TimeBaseId(0), "", 0, 0.0, 1.0);
        let base = base.cloned().unwrap_or_else(none);
        Request {
            id: d.id,
            stamp: 0,
            kind: d.kind,
            header,
            asked: Asked { handle, source: None, analysis: None, file, root: None },
            source: made::Source { unit: Unit::none(), base },
            blank,
            words: self.words_of(d),
        }
    }

    /// Which results anybody looks at: what is plotted, on the map or selected, highlights that
    /// are shown, and what those are made from.
    fn want_results(&mut self) {
        let mut wanted: HashSet<FileId> = self.drawn_series().iter().map(|k| k.file).collect();
        if let crate::app::Selection::Series(key) = self.selection {
            wanted.insert(key.file);
        }
        // Each comes after what it was made from.
        for d in self.post.results.iter_mut().rev() {
            d.wanted = match d.kind {
                ScriptKind::Highlight => d.shown,
                // All of them are in tables.
                ScriptKind::Kpi => true,
                ScriptKind::TimeSeries | ScriptKind::Analysis => false,
            } || wanted.contains(&d.id);
            if d.wanted {
                wanted.insert(d.source.file());
            }
        }
    }

    /// Have what is made of the time window made again, once that stays as it is.
    fn follow_window(&mut self) {
        self.post.waits = None;
        let shown = self.pane.window();
        if self.post.window.0 != shown {
            self.post.window = (shown, Some(Instant::now()));
        }
        let of_window = self.post.results.iter().filter(|d| d.range == Range::Window && d.wanted);
        let moved: Vec<FileId> = of_window
            .filter(|d| !d.busy() && d.window != self.times_for(d))
            .map(|d| d.id)
            .collect();
        if moved.is_empty() {
            return;
        }
        let since = self.post.window.1.map_or(STILL, |since| since.elapsed());
        if since < STILL {
            self.post.waits = Some(STILL - since);
            return;
        }
        for d in self.post.results.iter_mut().filter(|d| moved.contains(&d.id)) {
            d.spoil();
        }
    }

    /// Ask Python for a result that has to be made, once what it is made from is: one at a time,
    /// so that they are made in the order they are in and it is known which one is.
    pub(crate) fn make_results(&mut self) {
        self.want_results();
        self.follow_window();
        if self.post.registry == Registry::Loading {
            return; // the scripts may not be what they were
        }
        loop {
            let results = &self.post.results;
            let waiting = results.iter().filter(|d| d.busy()).count();
            let (done, _) = self.post.batch;
            self.post.batch = if waiting == 0 { (0, 0) } else { (done, done + waiting) };
            if waiting == 0 || results.iter().any(Derived::runs) {
                return;
            }
            let ready =
                |d: &&Derived| d.busy() && !self.result(d.source.file()).is_some_and(Derived::busy);
            let Some(id) = results.iter().find(ready).map(|d| d.id) else { return };
            match self.request_for(id) {
                Ok(mut request) => {
                    self.post.stamp += 1;
                    let stamp = self.post.stamp;
                    request.stamp = stamp;
                    let d = self.result(id).expect("asked for above");
                    let window = self.times_for(d);
                    let version = self.post.script(&d.script).map(|s| s.version.clone());
                    let d = self.result_mut(id).expect("asked for above");
                    (d.stale, d.running, d.window) = (false, Some(stamp), window);
                    d.version = version.unwrap_or_default();
                    let config = self.scripts_config();
                    process_job(&self.jobs, &self.post.host, config, request);
                }
                Err(failure) => self.made(id, None, Err(failure)),
            }
        }
    }

    /// Take in a result, or why there is none. `stamp` is the request it answers.
    pub(crate) fn made(&mut self, id: FileId, stamp: Option<u64>, made: Result<Made, Failure>) {
        let Some(d) = self.result_mut(id) else { return };
        if d.running != stamp {
            return; // asked for anew since
        }
        let key = d.key();
        let had_kpis = d.kpis().is_some();
        let mut alias = None;
        let failed = match made {
            Ok(made) => {
                d.running = None;
                d.stamp = stamp.unwrap_or_default();
                d.dataset = made.handle.dataset();
                d.handle = Some(made.handle);
                d.output = made.output;
                d.failure = None;
                alias = Some((std::mem::replace(&mut d.alias, made.alias.clone()), made.alias));
                // Another language may be spoken than when it was asked for.
                if !d.stale {
                    let named = self.named(id);
                    if let Some((d, named)) = self.result_mut(id).zip(named) {
                        d.dataset = Arc::new(named);
                    }
                }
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
        self.post.batch.0 += 1;
        // One the user gave stays.
        if let Some((before, now)) = alias.filter(|(before, now)| before != now) {
            let of = Named::Series(key);
            if self.aliases.typed(of) == before.as_deref().unwrap_or_default() {
                self.aliases.set(of, now.map_or_else(String::new, |now| now.to_string()));
            }
        }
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
        if self.result(id).is_some_and(|d| d.kpis().is_some()) {
            self.settle_kpis(key, !had_kpis);
        }
    }
}
