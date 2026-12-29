//! Post processing: what the user's own Python scripts make of time series -- others, analyses
//! such as a spectrum, highlights on their plots, and KPIs, which are numbers with names.
//!
//! A script is a Python file in a folder of the user's, and in which of the folders in that says
//! what it makes ([`ScriptKind`]); `scripts/README.md` says what it holds. The scripts run
//! in the user's own Python, a process of its own ([`python`]): the viewer links no Python, and a
//! script has whatever the user installed for it. What a script is told, and can ask while it
//! runs, is in [`asked`]. What it makes of a series is a [`Derived`] ([`derived`]): a dataset of
//! one series, in memory ([`made`]), with an id like a file's -- so that all the app does with a
//! series, plotting, transforming, converting, works for it too -- and it can be the source of
//! another. The menus and the dialog of it all are in [`ui`].
//!
//! Python is started when the scripts are first asked for, not before.

pub mod adds;
pub mod asked;
pub mod browse;
pub mod chosen;
pub mod derive;
pub mod derived;
mod extent;
mod listing;
pub mod made;
pub mod place;
pub mod python;
pub mod source;
pub mod ui;
mod words;

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tsmodel::{DType, SeriesId, SeriesInfo};

use crate::carbon::{self, Icon, Tokens};
use crate::colourmap::contrast;
use crate::files::FileId;
use crate::i18n::{self, Lang, Locale, Spoken};
use crate::text::quoted;
use crate::tr;
pub use derived::{Derived, MadeOf, Order, Range};
pub use made::{Analysis, Highlight, Kpi, Output, Shape, Span};
pub use python::{default_python, Config, Failure, Hello};
pub use words::Translations;

// --- what a script is ----------------------------------------------------------------------

/// What a script makes, which the folder it is in says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ScriptKind {
    #[default]
    TimeSeries,
    Analysis,
    Highlight,
    Kpi,
}

impl ScriptKind {
    /// Whether what it makes has values of its own: samples, in a unit, that a plot can move and
    /// scale. Highlights are at those of what they were found in, and each KPI is by itself.
    pub fn has_values(self) -> bool {
        matches!(self, ScriptKind::TimeSeries | ScriptKind::Analysis)
    }

    pub const ALL: [ScriptKind; 4] =
        [ScriptKind::TimeSeries, ScriptKind::Analysis, ScriptKind::Highlight, ScriptKind::Kpi];

    /// The folder its scripts are in.
    pub const fn folder(self) -> &'static str {
        match self {
            ScriptKind::TimeSeries => "timeseries",
            ScriptKind::Analysis => "analysis",
            ScriptKind::Highlight => "highlights",
            ScriptKind::Kpi => "kpi",
        }
    }

    pub fn of_folder(folder: &str) -> Option<ScriptKind> {
        ScriptKind::ALL.into_iter().find(|k| k.folder() == folder)
    }

    /// What is above its scripts in a list.
    pub fn title(self) -> &'static str {
        match self {
            ScriptKind::TimeSeries => tr!("chrome-tab-time-series"),
            ScriptKind::Analysis => tr!("chrome-tab-analysis"),
            ScriptKind::Highlight => tr!("post-highlights"),
            ScriptKind::Kpi => tr!("chrome-tab-kpis"),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            ScriptKind::TimeSeries => Icon::ChartLine,
            ScriptKind::Analysis => Icon::ChartHistogram,
            ScriptKind::Highlight => Icon::Flag,
            ScriptKind::Kpi => Icon::Meter,
        }
    }

    /// What is written in where something is of this kind.
    pub fn colour(self, t: &Tokens) -> egui::Color32 {
        match self {
            ScriptKind::TimeSeries => t.post_series,
            ScriptKind::Analysis => t.post_analysis,
            ScriptKind::Highlight => t.post_highlight,
            ScriptKind::Kpi => t.post_kpi,
        }
    }

    /// The same on any ground: the first of its tones that can be read there, or else the one that
    /// is read the best.
    pub fn ink_on(self, ground: egui::Color32) -> egui::Color32 {
        const LEAST: f32 = 4.5;
        let themes = [false, true].map(carbon::tokens);
        let tags = themes.map(|t| match self {
            ScriptKind::TimeSeries => t.tag_blue,
            ScriptKind::Analysis => t.tag_magenta,
            ScriptKind::Highlight => t.tag_teal,
            ScriptKind::Kpi => t.tag_purple,
        });
        let tones = themes.map(|t| self.colour(t)).into_iter().chain(tags.map(|tag| tag.text));
        let tones: Vec<_> = tones.map(|ink| (ink, contrast(ink, ground))).collect();
        let first = tones.iter().find(|(_, reads)| *reads >= LEAST);
        let best = || tones.iter().max_by(|a, b| a.1.total_cmp(&b.1));
        first.or_else(best).expect("it has tones").0
    }
}

/// What a script takes; and, but for the one that is either, what there is to be taken.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Input {
    #[default]
    Series,
    Analysis,
    /// A series or an analysis.
    Any,
    /// A group of a file, or all of it.
    Group,
    File,
    /// Either of these.
    GroupOrFile,
    /// A series, a group or a file.
    AnyOfFile,
}

/// What the values of a series are for a script, which says which of these it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Numbers,
    Complex,
    Text,
    Records,
    Bytes,
}

impl ValueKind {
    pub const ALL: [ValueKind; 5] = [
        ValueKind::Numbers,
        ValueKind::Complex,
        ValueKind::Text,
        ValueKind::Records,
        ValueKind::Bytes,
    ];

    pub fn of(dtype: DType) -> ValueKind {
        match dtype {
            DType::C32 | DType::C64 => ValueKind::Complex,
            DType::Str => ValueKind::Text,
            DType::Record => ValueKind::Records,
            DType::Bytes => ValueKind::Bytes,
            _ => ValueKind::Numbers,
        }
    }

    /// What a script calls it.
    pub const fn name(self) -> &'static str {
        match self {
            ValueKind::Numbers => "numbers",
            ValueKind::Complex => "complex",
            ValueKind::Text => "text",
            ValueKind::Records => "records",
            ValueKind::Bytes => "bytes",
        }
    }

    /// What it is called to the user.
    pub fn title(self) -> &'static str {
        match self {
            ValueKind::Numbers => tr!("post-holds-numbers"),
            ValueKind::Complex => tr!("post-holds-complex"),
            ValueKind::Text => tr!("post-holds-text"),
            ValueKind::Records => tr!("post-holds-records"),
            ValueKind::Bytes => tr!("post-holds-bytes"),
        }
    }
}

/// What a setting of a script can be set to.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Bool,
    Int,
    Float,
    Text,
    /// One of these. It is set to what the script calls it, whatever it is shown as.
    Choice(Vec<Spoken>),
    /// Another series of the file, at first the one this search finds.
    Channel(String),
    /// Several series, in an order, as [`chosen`] has them.
    Channels,
}

/// A series as the value of a setting: which it is, and its name for whoever reads it.
pub fn channel(id: SeriesId, name: &str) -> Value {
    json!({"series": id.0, "name": name})
}

/// The series a value of a setting is, if it is one.
pub fn channel_of(value: &Value) -> Option<SeriesId> {
    Some(SeriesId(u32::try_from(value.get("series")?.as_u64()?).ok()?))
}

/// A setting a script declares.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    /// The argument it is given as.
    pub name: String,
    /// Its name as the menu writes it: `remove_mean` is Remove mean.
    pub title: Spoken,
    /// What it is for, if the script says that of it alone.
    pub description: Spoken,
    pub kind: Kind,
    pub default: Value,
    /// What the values of a series can be that it is set to: what the script takes.
    pub holds: Vec<ValueKind>,
}

impl Setting {
    fn from_json(value: &Value, words: &Translations, holds: &[ValueKind]) -> Option<Setting> {
        let name = value.get("name")?.as_str()?.to_owned();
        let kind = match value.get("kind")?.as_str()? {
            "bool" => Kind::Bool,
            "int" => Kind::Int,
            "float" => Kind::Float,
            "text" => Kind::Text,
            "choice" => {
                let choices = value.get("choices")?.as_array()?;
                let choices = choices.iter().filter_map(Value::as_str);
                let of = |c: &str| words.of(c.to_owned(), &["settings", &name, "choices", c]);
                Kind::Choice(choices.map(of).collect())
            }
            "channel" => Kind::Channel(value.get("find")?.as_str()?.to_owned()),
            "channels" => Kind::Channels,
            _ => return None,
        };
        Some(Setting {
            title: words.of(capital(&spoken(&name)), &["settings", &name, "name"]),
            description: words.of(String::new(), &["settings", &name, "description"]),
            kind,
            default: value.get("default")?.clone(),
            holds: holds.to_vec(),
            name,
        })
    }

    /// Whether it can be set to this series.
    pub fn fits(&self, series: &SeriesInfo) -> bool {
        self.holds.contains(&ValueKind::of(series.dtype))
    }

    /// Whether it can be set to this: what it was set to may not fit it any more once the
    /// script was changed.
    pub fn takes(&self, value: &Value) -> bool {
        match &self.kind {
            Kind::Bool => value.is_boolean(),
            Kind::Int => value.is_i64(),
            Kind::Float => value.is_number(),
            Kind::Text => value.is_string(),
            Kind::Choice(choices) => {
                value.as_str().is_some_and(|v| choices.iter().any(|c| c.original() == v))
            }
            Kind::Channel(_) => channel_of(value).is_some(),
            Kind::Channels => chosen::list_of(value).is_some(),
        }
    }

    /// A value it is set to, as it is read.
    pub fn shown(&self, value: &Value) -> String {
        match (&self.kind, value) {
            (Kind::Choice(choices), Value::String(is)) => {
                let choice = choices.iter().find(|c| c.original() == is);
                choice.map_or_else(|| is.clone(), Spoken::to_string)
            }
            _ => shown(value),
        }
    }

    /// What it is set to as part of a name: `remove mean = true`.
    pub fn told(&self, value: &Value) -> String {
        let name = self.title.translated().map_or_else(|| spoken(&self.name), str::to_owned);
        format!("{name} = {}", self.shown(value))
    }
}

fn capital(name: &str) -> String {
    let mut c = name.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// A Python name as words.
fn spoken(name: &str) -> String {
    name.replace('_', " ").trim().to_owned()
}

/// What settings are set to, where that is not their default.
pub type Changed = BTreeMap<String, Value>;

/// A value of a setting as it is read: a text without its quotes, a series by its name, and several
/// by their aliases where they have some.
pub fn said(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "none".to_owned(),
        v => match (v.get("name").and_then(Value::as_str), chosen::list_of(v)) {
            (Some(channel), _) => channel.to_owned(),
            (None, Some(all)) => {
                let all: Vec<&str> = all.iter().map(chosen::Listed::called).collect();
                all.join(", ")
            }
            (None, None) => v.to_string(),
        },
    }
}

/// [`said`], for the user to read.
pub fn shown(value: &Value) -> String {
    match value {
        Value::Null => tr!("post-value-none").to_owned(),
        Value::Bool(true) => tr!("post-value-true").to_owned(),
        Value::Bool(false) => tr!("post-value-false").to_owned(),
        Value::Number(n) => i18n::localised(n.to_string()),
        value => said(value),
    }
}

/// A script, as its file declares it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Script {
    /// Its file in the folder of the scripts, without the `.py`: `analysis/spectrum`, or
    /// `analysis/engine/orders` in a folder of the user's own. That of a draft begins with
    /// [`DRAFT`].
    pub key: String,
    pub kind: ScriptKind,
    /// What it is called wherever it is not listed in its folder: its title, after the folders it
    /// is in where another one has the same.
    pub name: Spoken,
    /// What it calls itself.
    pub title: Spoken,
    /// The first paragraph of what it says of itself.
    pub description: Spoken,
    /// The rest of that, which says what its settings mean, if anything does.
    pub notes: Spoken,
    /// In the order the script has them.
    pub settings: Arc<[Setting]>,
    /// All it has in other languages, of what it returns as well.
    pub words: Translations,
    pub input: Input,
    /// What the values of the series are that it takes, or some of those in the group or the file.
    pub holds: Vec<ValueKind>,
    /// Whether what it highlights is to be seen in whatever is plotted over the same time.
    pub attach: bool,
    /// Whether it wants the whole file, to look for what it needs in it.
    pub dataset: bool,
    /// Another one whenever its text is another, or that of what it imports out of the folder; but
    /// not where only [`Script::ai`] is.
    pub version: String,
    /// What it says of the AI it was written by, if it was.
    pub ai: Option<String>,
    /// Why it cannot be used.
    pub error: Option<Failure>,
}

impl Script {
    /// A script from what the host says of it.
    fn from_json(value: &Value) -> Option<Script> {
        let text = |k: &str| value.get(k).and_then(Value::as_str).map(str::to_owned);
        let key = text("key")?;
        let settings = value.get("settings").and_then(Value::as_array);
        let is = |k: &str| value.get(k).and_then(Value::as_bool).unwrap_or_default();
        let words = Translations::from_json(value.get("translations"));
        let title = words.of(text("name").unwrap_or_else(|| key.clone()), &["name"]);
        let holds = match value.get("takes").and_then(Value::as_array) {
            Some(takes) => {
                let named = |of: &ValueKind| takes.iter().any(|v| v == of.name());
                ValueKind::ALL.into_iter().filter(named).collect()
            }
            // One that cannot be used says so wherever it might be looked for.
            None if value.get("error").is_some() => ValueKind::ALL.to_vec(),
            None => vec![ValueKind::Numbers],
        };
        Some(Script {
            kind: ScriptKind::of_folder(bare(&key).split('/').next()?)?,
            input: match value.get("input").and_then(Value::as_str) {
                Some("analysis") => Input::Analysis,
                Some("any") => Input::Any,
                Some("group") => Input::Group,
                Some("file") => Input::File,
                Some("group or file") => Input::GroupOrFile,
                Some("series, group or file") => Input::AnyOfFile,
                _ => Input::Series,
            },
            attach: is("attach"),
            dataset: is("dataset"),
            version: text("version").unwrap_or_default(),
            ai: text("ai").map(quoted),
            name: title.clone(),
            title,
            description: words
                .of(text("description").map(quoted).unwrap_or_default(), &["description"]),
            notes: words.of(text("notes").unwrap_or_default(), &["notes"]),
            settings: settings
                .map(|s| s.iter().filter_map(|s| Setting::from_json(s, &words, &holds)).collect())
                .unwrap_or_default(),
            holds,
            words,
            error: text("error").map(|error| Failure {
                text: quoted(error),
                detail: text("traceback").map(quoted).unwrap_or_default(),
            }),
            key,
        })
    }

    /// All that can be said of it by its file in the folder of the scripts: what it is called there.
    fn of_file(file: &str) -> Option<Script> {
        let key = file.strip_suffix(".py").unwrap_or(file);
        let name = spoken(key.rsplit('/').next()?);
        Script::from_json(&serde_json::json!({"key": key, "name": capital(&name)}))
    }

    /// Whether it can be run on this.
    pub fn takes(&self, given: Input) -> bool {
        match self.input {
            Input::Any => matches!(given, Input::Series | Input::Analysis),
            Input::GroupOrFile => matches!(given, Input::Group | Input::File),
            Input::AnyOfFile => matches!(given, Input::Series | Input::Group | Input::File),
            one => one == given,
        }
    }

    /// Whether it is one that the AI wrote and nobody saved yet.
    pub fn is_draft(&self) -> bool {
        self.key.starts_with(DRAFT)
    }

    /// The folders it is listed in below its kind, the outermost first, as they are called in the
    /// viewer. None for a draft: that theirs are named after chats is of no use to anybody.
    pub fn folders(&self) -> Vec<&str> {
        if self.is_draft() {
            return Vec::new();
        }
        let mut parts: Vec<&str> = self.key.split('/').skip(1).collect();
        parts.pop();
        if self.is_standard() {
            parts[0] = tr!("post-standard");
        }
        parts
    }

    /// Whether it is where those are that come with the viewer.
    pub fn is_standard(&self) -> bool {
        !self.is_draft() && self.key.split('/').nth(1) == Some(STANDARD_TOOLS)
    }
}

/// Before the keys of the scripts that the AI wrote and nobody saved yet, which are in a folder of
/// their own. `host.py` has the same.
pub const DRAFT: &str = "draft:";

/// A key without what says that it is a draft's.
pub fn bare(key: &str) -> &str {
    key.strip_prefix(DRAFT).unwrap_or(key)
}

/// What the file of a script is called in its folder.
pub fn file_of(key: &str) -> String {
    format!("{}.py", bare(key))
}

/// Call scripts of a kind that have the same name by the folders they are in as well.
fn tell_apart(scripts: &mut [Script]) {
    // Two may have the same name in one language only.
    let told = |lang: Option<Lang>| -> Vec<String> {
        let title = |s: &Script| match lang {
            Some(lang) => s.title.in_language(lang).to_owned(),
            None => s.title.original().to_owned(),
        };
        let mut called: HashMap<(ScriptKind, String), usize> = HashMap::new();
        // Drafts are not listed: nobody takes one for another that is.
        for s in scripts.iter().filter(|s| !s.is_draft()) {
            *called.entry((s.kind, title(s))).or_default() += 1;
        }
        let many = |s: &Script| called.get(&(s.kind, title(s))).copied().unwrap_or_default();
        let of = |s: &Script| match (many(s), s.folders()) {
            (2.., folders) if !folders.is_empty() => format!("{}/{}", folders.join("/"), title(s)),
            _ => title(s),
        };
        let locale = Locale { lang: lang.unwrap_or_default(), ..Locale::ENGLISH };
        i18n::with(locale, || scripts.iter().map(of).collect())
    };
    let originals = told(None);
    let others: Vec<(Lang, Vec<String>)> = Lang::all().map(|l| (l, told(Some(l)))).collect();
    for (i, (s, original)) in scripts.iter_mut().zip(originals).enumerate() {
        let others = others.iter().filter(|(_, names)| names[i] != original);
        let others = others.map(|(lang, names)| (*lang, names[i].clone())).collect();
        s.name = Spoken::new(original, others);
    }
}

/// What is known of the scripts in the folder.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Registry {
    /// Nobody asked yet.
    #[default]
    Unknown,
    Loading,
    Loaded(Vec<Script>),
    /// Python did not start, or could not read them.
    Failed(Failure),
}

// --- what the app keeps of it --------------------------------------------------------------

/// The scripts, what they made, and the menus and the dialog that are open.
#[derive(Default)]
pub struct Post {
    pub registry: Registry,
    /// The scripts as they were last read.
    known: Vec<Script>,
    /// What the scripts made, each after what it was made from.
    pub results: Vec<Derived>,
    host: Arc<python::Host>,
    /// Numbers what is asked of Python, so that an answer nobody waits for any more is told
    /// from the one that is waited for.
    stamp: u64,
    /// What the folder held when the scripts were read.
    seen: u64,
    /// Another one whenever the samples of a file may be others: what Python keeps of them is
    /// known by it.
    epoch: u64,
    /// How many results were made since there was nothing to do, and how many are to be.
    batch: (usize, usize),
    /// The times the plots show, since when, and how long until what is made of them is.
    window: (Option<[f64; 2]>, Option<Instant>),
    pub(crate) waits: Option<Duration>,
    /// When there is something of what the times are picked of.
    extents: extent::Extents,
    /// The result whose settings are open in a menu.
    pub open: Option<FileId>,
    /// Whether KPIs are made of all that is like what they are asked of.
    pub to_all: bool,
    /// The dialog of Options ▸ Post Processing Settings, while it is open.
    pub draft: Option<ui::Draft>,
    /// The dialog of *Detailed Post Processing*, while it is open.
    pub derive: Option<derive::Derive>,
    /// The script the right panel shows.
    pub source: source::Source,
    /// Where its widgets were drawn last frame, for the self-test.
    pub last: ui::Last,
}

impl Drop for Post {
    fn drop(&mut self) {
        // A script that never ends would go on without the viewer.
        self.host.stop();
    }
}

impl Post {
    /// Whether the scripts are being read, or a result is being made or will be.
    pub fn busy(&self) -> bool {
        let waits = self.registry == Registry::Loading || self.waits.is_some();
        waits || self.results.iter().any(Derived::busy)
    }

    /// Whether Python is at something.
    fn busy_now(&self) -> bool {
        self.registry == Registry::Loading || self.results.iter().any(Derived::runs)
    }

    /// Which Python runs the scripts, once one did.
    pub fn python(&self) -> Option<Hello> {
        self.host.is()
    }

    /// How often Python was started, scripts were run and samples sent.
    pub fn counted(&self) -> python::Counted {
        self.host.counted()
    }

    /// What Python is at, in words, and for how long.
    pub fn doing(&self) -> Option<python::Doing> {
        self.host.doing()
    }

    pub fn scripts(&self) -> &[Script] {
        match &self.registry {
            Registry::Loaded(scripts) => scripts,
            _ => &[],
        }
    }

    /// Those the user has: all but the drafts of the AI.
    pub fn saved(&self) -> impl Iterator<Item = &Script> {
        self.scripts().iter().filter(|s| !s.is_draft())
    }

    /// Whether some of the Standard Tools are not in the folder.
    pub fn lacks_standard(&self) -> bool {
        let there = |key: &str| self.scripts().iter().any(|s| s.key == key);
        let mut keys = STANDARD.iter().filter_map(|(name, _)| name.strip_suffix(".py"));
        keys.any(|key| !key.contains("/_") && !there(key))
    }

    /// Have the text of a script to show: as it was when the scripts were last read.
    pub fn read_source(&mut self, path: &Path) {
        self.source.read(path, self.seen);
    }

    /// What a script declares, or while they are read again what it did: what a result's row
    /// and its settings show stays as it is meanwhile.
    pub fn script(&self, key: &str) -> Option<&Script> {
        self.known.iter().find(|s| s.key == key)
    }
}

// --- settings ------------------------------------------------------------------------------

/// Options ▸ Post Processing Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostSettings {
    /// An interpreter, the folder of an environment, or a name on the PATH; empty for the
    /// platform's usual one.
    pub python: String,
    /// Where the scripts are; empty for the usual folder.
    pub folder: String,
    /// How many seconds a script may take; 0 for as long as it likes.
    pub limit: u32,
}

impl Default for PostSettings {
    fn default() -> PostSettings {
        PostSettings { python: String::new(), folder: String::new(), limit: 5 * 60 }
    }
}

impl PostSettings {
    /// Whether both have the same scripts, run by the same Python.
    pub fn same_scripts(&self, other: &PostSettings) -> bool {
        (&self.python, &self.folder) == (&other.python, &other.folder)
    }

    /// The folder of the scripts, the usual one if none is set.
    pub fn folder(&self) -> PathBuf {
        match self.folder.trim() {
            "" => default_folder(),
            folder => std::path::absolute(folder).unwrap_or_else(|_| folder.into()),
        }
    }

    /// What Python is started with; `drafts` is the folder of the scripts that nobody saved yet.
    pub fn config(&self, drafts: PathBuf) -> Config {
        let limits = python::Limits::of(self.limit);
        Config { python: self.python.trim().to_owned(), folder: self.folder(), drafts, limits }
    }
}

/// Where the scripts are unless the user says otherwise: `scripts` in the folder the platform
/// has for a program's data, where the viewer's settings are as well.
pub fn default_folder() -> PathBuf {
    crate::files::data_folder(false).join("scripts")
}

// --- the folder ----------------------------------------------------------------------------

/// How deep folders in the folders of the scripts are looked into: a link may lead back to one it
/// is in.
const DEEPEST: usize = 12;

/// Whether a file is Python's.
fn is_python(name: &str) -> bool {
    Path::new(name).extension().is_some_and(|x| x.eq_ignore_ascii_case("py"))
}

/// The Python files in a folder and in those in it, by their places in `root`, each with what the
/// system says of it: of every folder its own first, by their names. Those whose name begins with
/// `_` or `.` too, but for the folders called so where `all` is not set.
fn python_files(root: &Path, part: &str, all: bool) -> Vec<(String, std::fs::Metadata)> {
    fn walk(at: &Path, part: &str, all: bool, deep: usize, out: &mut Vec<(String, Metadata)>) {
        let there = std::fs::read_dir(at).into_iter().flatten().flatten();
        let named = there.filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())));
        // A link is what it leads to.
        let known = named.filter_map(|(name, path)| Some((name, std::fs::metadata(path).ok()?)));
        let (mut folders, mut files): (Vec<_>, Vec<_>) = known.partition(|(_, m)| m.is_dir());
        files.retain(|(name, _)| is_python(name));
        files.sort_by(|a, b| a.0.cmp(&b.0));
        folders.sort_by(|a, b| a.0.cmp(&b.0));
        let place = |name: &str| match part {
            "" => name.to_owned(),
            part => format!("{part}/{name}"),
        };
        out.extend(files.into_iter().map(|(name, m)| (place(&name), m)));
        let hidden = |name: &str| name == "__pycache__" || (!all && name.starts_with(['_', '.']));
        for (name, _) in folders.iter().filter(|(name, _)| deep > 0 && !hidden(name)) {
            walk(&at.join(name), &place(name), all, deep - 1, out);
        }
    }
    use std::fs::Metadata;
    let mut out = Vec::new();
    walk(&root.join(part), part, all, DEEPEST, &mut out);
    out
}

/// What the folders hold, as far as a change to a script shows in it: the Python files of the
/// scripts and of what they import from there, how large they are and when they were written.
pub fn look(config: &Config) -> u64 {
    let mut h = DefaultHasher::new();
    for root in [&config.folder, &config.drafts] {
        if root.as_os_str().is_empty() {
            continue;
        }
        // What is beside the folders of the scripts is not looked into any deeper: it may be
        // anything.
        let kinds = ScriptKind::ALL.map(ScriptKind::folder);
        let beside = std::fs::read_dir(root).into_iter().flatten().flatten();
        let beside = beside.filter_map(|e| Some((e.file_name().into_string().ok()?, e.metadata())));
        let mut files: Vec<_> = beside
            .filter_map(|(name, m)| Some((name, m.ok().filter(|m| m.is_file())?)))
            .filter(|(name, _)| is_python(name))
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        files.extend(kinds.iter().flat_map(|kind| python_files(root, kind, true)));
        for (path, m) in files {
            (path, m.len(), m.modified().ok()).hash(&mut h);
        }
    }
    h.finish()
}

macro_rules! standard {
    ($name:literal) => {
        ($name, include_str!(concat!("../../../../scripts/", $name)))
    };
}

/// The folder in that of each kind in which the scripts are that come with the viewer.
pub const STANDARD_TOOLS: &str = "Standard Tools";

/// The scripts that come with the viewer, and what is said of writing one: what is in the folder
/// `scripts` of the repository.
pub const STANDARD: [(&str, &str); 39] = [
    standard!("README.md"),
    standard!("EXPRESSIONS.md"),
    standard!("timeseries/README.md"),
    standard!("timeseries/Standard Tools/_shared.py"),
    standard!("timeseries/Standard Tools/_times.py"),
    standard!("timeseries/Standard Tools/clean.py"),
    standard!("timeseries/Standard Tools/derivative.py"),
    standard!("timeseries/Standard Tools/expression.py"),
    standard!("timeseries/Standard Tools/formula.py"),
    standard!("timeseries/Standard Tools/frequency_filter.py"),
    standard!("timeseries/Standard Tools/hdf5_extract_compound.py"),
    standard!("timeseries/Standard Tools/integral.py"),
    standard!("timeseries/Standard Tools/moving_window.py"),
    standard!("timeseries/Standard Tools/resample.py"),
    standard!("analysis/README.md"),
    standard!("analysis/Standard Tools/_shared.py"),
    standard!("analysis/Standard Tools/_times.py"),
    standard!("analysis/Standard Tools/correlation.py"),
    standard!("analysis/Standard Tools/expression.py"),
    standard!("analysis/Standard Tools/histogram.py"),
    standard!("analysis/Standard Tools/over_another.py"),
    standard!("analysis/Standard Tools/spectrogram.py"),
    standard!("analysis/Standard Tools/spectrum.py"),
    standard!("highlights/README.md"),
    standard!("highlights/Standard Tools/_shared.py"),
    standard!("highlights/Standard Tools/beyond_limit.py"),
    standard!("highlights/Standard Tools/events.py"),
    standard!("highlights/Standard Tools/extremes.py"),
    standard!("highlights/Standard Tools/gaps.py"),
    standard!("highlights/Standard Tools/gaps_in_all.py"),
    standard!("highlights/Standard Tools/peaks.py"),
    standard!("kpi/README.md"),
    standard!("kpi/Standard Tools/_shared.py"),
    standard!("kpi/Standard Tools/beyond_limit.py"),
    standard!("kpi/Standard Tools/comparison.py"),
    standard!("kpi/Standard Tools/file_overview.py"),
    standard!("kpi/Standard Tools/group_overview.py"),
    standard!("kpi/Standard Tools/statistics.py"),
    standard!("kpi/Standard Tools/time_in_zones.py"),
];

/// Make the folders of the scripts and write the Standard Tools into them. A file that is there
/// already stays as it is.
pub fn add_standard(folder: &Path) -> std::io::Result<()> {
    use std::io::Write;
    for kind in ScriptKind::ALL {
        std::fs::create_dir_all(folder.join(kind.folder()).join(STANDARD_TOOLS))?;
    }
    for (name, text) in STANDARD {
        match std::fs::File::create_new(folder.join(name)) {
            Ok(mut file) => file.write_all(text.as_bytes())?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// When the viewer starts: where the folder of the scripts is not there, make it with the Standard
/// Tools in it, and say whether that was so. In one that is there nothing is touched, whatever is
/// in it or is not.
///
/// It is there as a whole or not at all: what is written half is not taken for the user's own the
/// next time. A folder in one that is not there either may be on a drive that is not connected, and
/// is not made, unless it is the usual one.
pub fn first_start(folder: &Path) -> std::io::Result<bool> {
    // A link that leads nowhere is the user's, too.
    if folder.symlink_metadata().is_ok() {
        return Ok(false);
    }
    let Some(parent) = folder.parent() else { return Ok(false) };
    if folder == default_folder() {
        std::fs::create_dir_all(parent)?;
    } else if !parent.is_dir() {
        return Ok(false);
    }
    let beside = parent.join(format!(".multi-viewer-scripts-{}", std::process::id()));
    let made = add_standard(&beside).and_then(|()| {
        // Another viewer that was started at the same time may have been quicker.
        if folder.exists() {
            return Ok(false);
        }
        std::fs::rename(&beside, folder).map(|()| true)
    });
    if !matches!(made, Ok(true)) {
        let _ = std::fs::remove_dir_all(&beside);
    }
    made
}

/// Show the folder in the platform's file manager, making it first if it is not there.
pub fn open_folder(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let opener = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(opener)
        .arg(folder)
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|e| tr!("post-not-opened", opener = opener, e = e))?;
    // Waited for, so that nothing is left of it once it is done.
    let _ = std::thread::Builder::new().name("open folder".into()).spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_script_is_read_from_what_the_host_says() {
        let s = Script::from_json(&json!({
            "key": "timeseries/smooth", "name": "Smooth", "description": "A mean.",
            "settings": [
                {"name": "window", "kind": "int", "default": 21},
                {"name": "ends", "kind": "choice", "default": "cut", "choices": ["cut", "shrink"]},
                {"name": "remove_mean", "kind": "bool", "default": false},
                {"name": "by", "kind": "channel", "default": null, "find": "speed*"},
            ],
            "version": "1",
        }))
        .unwrap();
        assert_eq!((s.key.as_str(), s.name.as_str()), ("timeseries/smooth", "Smooth"));
        assert_eq!((s.kind, s.version.as_str(), &s.error), (ScriptKind::TimeSeries, "1", &None));
        assert_eq!(s.holds, [ValueKind::Numbers], "what it says nothing of is as it always was");
        let [window, ends, mean, by] = &s.settings[..] else { panic!("{:?}", s.settings) };
        assert!(
            window.takes(&json!(5)) && !window.takes(&json!(5.5)) && !window.takes(&json!("5"))
        );
        assert!(ends.takes(&json!("shrink")) && !ends.takes(&json!("wrap")));
        assert_eq!((mean.title.as_str(), &mean.default), ("Remove mean", &json!(false)));
        let speed = channel(SeriesId(7), "speed_1");
        assert_eq!((by.takes(&speed), by.takes(&json!("speed_1"))), (true, false));
        assert_eq!((channel_of(&speed), said(&speed).as_str()), (Some(SeriesId(7)), "speed_1"));
        assert_eq!(by.kind, Kind::Channel("speed*".into()));

        let broken =
            json!({"key": "kpi/b", "name": "b", "error": "SyntaxError", "traceback": "line 1"});
        let broken = Script::from_json(&broken).unwrap();
        let error = Failure { text: "SyntaxError".into(), detail: "line 1".into() };
        assert_eq!((broken.name.as_str(), &broken.error), ("b", &Some(error)));
        assert!(Script::from_json(&json!({"key": "b", "name": "b"})).is_none());
    }

    #[test]
    fn a_script_takes_what_its_input_says() {
        let takes = |input: &str| {
            let s = json!({"key": "analysis/a", "input": input});
            let s = Script::from_json(&s).unwrap();
            [Input::Series, Input::Analysis, Input::Group, Input::File].map(|of| s.takes(of))
        };
        assert_eq!(takes("series"), [true, false, false, false]);
        assert_eq!(takes("analysis"), [false, true, false, false]);
        assert_eq!(takes("any"), [true, true, false, false]);
        assert_eq!(takes("group"), [false, false, true, false]);
        assert_eq!(takes("file"), [false, false, false, true]);
        assert_eq!(takes("group or file"), [false, false, true, true]);
    }

    #[test]
    fn a_script_takes_the_values_it_says() {
        let holds = |more: Value| {
            let mut s = json!({"key": "timeseries/a"});
            s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            Script::from_json(&s).unwrap().holds
        };
        assert_eq!(holds(json!({"takes": ["text"]})), [ValueKind::Text]);
        assert_eq!(
            holds(json!({"takes": ["bytes", "numbers"]})),
            [ValueKind::Numbers, ValueKind::Bytes]
        );
        assert_eq!(holds(json!({"error": "SyntaxError"})), ValueKind::ALL);
        let of = [DType::Bool, DType::F32, DType::C64, DType::Str, DType::Record, DType::Bytes];
        let of = of.map(|dtype| ValueKind::of(dtype).name());
        assert_eq!(of, ["numbers", "numbers", "complex", "text", "records", "bytes"]);
    }

    #[test]
    fn the_standard_tools_are_added_and_never_written_over() {
        let name = format!("multi-viewer standard {}", std::process::id());
        let folder = std::env::temp_dir().join(name).join("scripts");
        let drafts = folder.with_file_name("drafts");
        let config = Config { folder: folder.clone(), drafts, ..Config::default() };
        let look = || look(&config);
        let empty = look();
        // One from before there were folders is the user's, and nothing that is read.
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("notes.txt"), "mine").unwrap();
        assert_eq!(look(), empty);
        add_standard(&folder).unwrap();
        let added = look();
        assert_ne!(empty, added);
        for kind in ScriptKind::ALL {
            let tools = folder.join(kind.folder()).join(STANDARD_TOOLS);
            let there = std::fs::read_dir(tools).unwrap().count();
            let of_kind = |(name, _): &&(&str, &str)| {
                name.starts_with(kind.folder()) && name.contains(STANDARD_TOOLS)
            };
            assert_eq!(there, STANDARD.iter().filter(of_kind).count(), "{kind:?}");
            assert!(folder.join(kind.folder()).join("README.md").is_file(), "{kind:?}");
        }
        let clean = folder.join("timeseries/Standard Tools/clean.py");
        std::fs::write(&clean, "mine").unwrap();
        assert_ne!(look(), added);
        add_standard(&folder).unwrap();
        assert_eq!(std::fs::read_to_string(&clean).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(folder.join("notes.txt")).unwrap(), "mine");
        std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }

    /// What is on the disk in the folder of the repository, and what of it is in the viewer.
    #[test]
    fn every_standard_tool_comes_with_the_viewer() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts");
        let mut there = vec!["EXPRESSIONS.md".to_owned(), "README.md".to_owned()];
        for kind in ScriptKind::ALL.map(ScriptKind::folder) {
            there.push(format!("{kind}/README.md"));
            for entry in std::fs::read_dir(root.join(kind).join(STANDARD_TOOLS)).unwrap() {
                let name = entry.unwrap().file_name().into_string().unwrap();
                if name != "__pycache__" {
                    there.push(format!("{kind}/{STANDARD_TOOLS}/{name}"));
                }
            }
        }
        let mut with = STANDARD.map(|(name, _)| name).to_vec();
        with.sort_unstable();
        there.sort_unstable();
        assert_eq!(with, there);
    }

    #[test]
    fn the_first_start_makes_the_folder_and_no_other_one_touches_it() {
        let name = format!("multi-viewer first start {}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let count = |of: &Path| std::fs::read_dir(of).unwrap().count();
        // Not there: all of it is made, and nothing is left beside it.
        let folder = root.join("scripts");
        assert!(first_start(&folder).unwrap());
        for (name, text) in STANDARD {
            assert_eq!(std::fs::read_to_string(folder.join(name)).unwrap(), text, "{name}");
        }
        assert_eq!(count(&root), 1);
        // There: nothing is, whether something is missing or all of it.
        std::fs::remove_dir_all(folder.join("kpi")).unwrap();
        assert!(!first_start(&folder).unwrap());
        assert!(!folder.join("kpi").exists());
        let empty = root.join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert!(!first_start(&empty).unwrap());
        assert_eq!(count(&empty), 0);
        // One on a drive that is not there is not made.
        assert!(!first_start(&root.join("drive/scripts")).unwrap());
        assert!(!root.join("drive").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_folder_is_the_platform_s_unless_one_is_set() {
        assert!(PostSettings::default().folder().ends_with("multi-viewer/scripts"));
        assert!(PostSettings::default().folder().is_absolute());
        let set = PostSettings { folder: " scripts ".into(), ..Default::default() };
        assert!(set.folder().is_absolute() && set.folder().ends_with("scripts"));
    }
}
