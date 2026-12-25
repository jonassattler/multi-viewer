//! What the AI can do in the viewer. Each [`Tool`] is something that a person can do as well, and
//! most of them queue the same [`Action`](crate::app::Action)s that a click does, so that the AI can
//! do no more than that.
//!
//! What it is told of the viewer has ids in it, and with those it says what it means: `1` is a file,
//! `1:g3` a group in it, `1:12` a series, and what a script made has the number of a file of its
//! own: `7:0`.

pub mod code;
pub mod data;
pub mod read;
mod ui;

pub use read::{state, LOOK};

use std::collections::HashMap;

use llm::ToolSpec;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tsmodel::{GroupId, SeriesId};

use super::own::Own;
use crate::app::App;
use crate::files::{FileId, SeriesKey};
use crate::post::MadeOf;
use crate::tr;

/// What a tool is about, which decides whether it has to be allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    /// It only looks.
    Read,
    /// It changes what the viewer shows.
    Ui,
    /// It runs code that the AI wrote, or that the user did for it.
    Code,
    /// It talks with the user.
    Talk,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Read, Kind::Ui, Kind::Code, Kind::Talk];

    pub fn title(self) -> &'static str {
        match self {
            Kind::Read => "Looking",
            Kind::Ui => "Working the viewer",
            Kind::Code => "Running code",
            Kind::Talk => "Talking",
        }
    }
}

/// What a tool came to.
pub enum Step {
    Done(Returned),
    /// It takes longer: it is asked in every frame whether it is done.
    Later(Later),
}

/// Asked in every frame: None until it is done.
type Poll = Box<dyn FnMut(&mut App) -> Option<Result<Returned, String>>>;
type Stops = Box<dyn FnOnce(&mut App)>;

pub struct Later {
    pub poll: Poll,
    /// What is to be done where the user does not want to wait for it.
    pub stop: Option<Stops>,
}

impl Later {
    pub fn new(poll: impl FnMut(&mut App) -> Option<Result<Returned, String>> + 'static) -> Later {
        Later { poll: Box::new(poll), stop: None }
    }

    pub fn or_stop(mut self, stop: impl FnOnce(&mut App) + 'static) -> Later {
        self.stop = Some(Box::new(stop));
        self
    }
}

/// What a tool returned to the model, and what of it the user sees besides.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Returned {
    pub text: String,
    /// PNGs.
    pub pictures: Vec<Vec<u8>>,
}

impl From<Value> for Returned {
    fn from(value: Value) -> Returned {
        Returned { text: value.to_string(), pictures: Vec::new() }
    }
}

impl From<String> for Returned {
    fn from(text: String) -> Returned {
        Returned { text, pictures: Vec::new() }
    }
}

impl From<Value> for Step {
    fn from(value: Value) -> Step {
        Step::Done(value.into())
    }
}

pub struct Tool {
    pub name: &'static str,
    pub kind: Kind,
    /// Whether it asks in any case, unless the user's file says otherwise.
    pub always: bool,
    /// What it is for, as the model is told.
    pub about: &'static str,
    /// The schemas of what it takes.
    pub input: fn() -> Fields,
    /// What it is about to do with this input, for the user.
    pub says: fn(&App, &Input) -> String,
    pub run: fn(&mut App, &Input) -> Result<Step, String>,
}

/// All of them, as they are listed.
pub fn all() -> impl Iterator<Item = &'static Tool> {
    read::TOOLS.iter().chain(ui::TOOLS).chain(code::TOOLS)
}

pub fn tool(name: &str) -> Option<&'static Tool> {
    all().find(|t| t.name == name)
}

impl Tool {
    pub fn spec(&self) -> ToolSpec {
        let input = (self.input)().schema();
        ToolSpec { name: self.name.to_owned(), description: self.described(), input }
    }

    /// What it is for, with the names of buttons as the user has them.
    pub fn described(&self) -> String {
        self.about.replace("{save_script}", tr!("ai-save-script"))
    }
}

/// What the model calls: a tool of the viewer, or one that the user wrote.
#[derive(Clone)]
pub enum Called {
    Built(&'static Tool),
    Own(Own),
}

impl Called {
    pub fn of(app: &App, name: &str) -> Result<Called, String> {
        let own = || app.ai.own.get(name).cloned().map(Called::Own);
        tool(name).map(Called::Built).or_else(own).ok_or_else(|| format!("There is no tool {name}"))
    }

    pub fn kind(&self) -> Kind {
        match self {
            Called::Built(tool) => tool.kind,
            Called::Own(_) => Kind::Code,
        }
    }

    /// Whether it asks in any case.
    pub fn always(&self) -> bool {
        matches!(self, Called::Built(tool) if tool.always)
    }

    pub fn says(&self, app: &App, input: &Input) -> String {
        match self {
            Called::Built(tool) => (tool.says)(app, input),
            Called::Own(own) => own.says(input),
        }
    }

    /// What is wrong with the input, as far as that can be said before it is run.
    pub fn check(&self, app: &App, input: &Value) -> Result<(), String> {
        match self {
            Called::Built(tool) => {
                (tool.input)().check(input)?;
                code::wrong(tool.name, app, &Input(input))
            }
            Called::Own(own) => own.fields.check(input),
        }
    }

    pub fn run(&self, app: &mut App, input: &Value) -> Result<Step, String> {
        self.check(app, input)?;
        match self {
            Called::Built(tool) => (tool.run)(app, &Input(input)),
            Called::Own(own) => code::run_own(app, own, &Input(input)),
        }
    }
}

// --- what a tool takes -----------------------------------------------------------------------

/// The fields of what a tool takes, and which of them it needs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fields {
    fields: Map<String, Value>,
    needed: Vec<String>,
}

impl Fields {
    pub fn none() -> Fields {
        Fields::default()
    }

    /// Those of a tool that says them itself.
    pub fn told(fields: Map<String, Value>, needed: Vec<String>) -> Fields {
        Fields { fields, needed }
    }

    /// One it needs.
    #[must_use]
    pub fn need(mut self, name: &'static str, schema: Value) -> Fields {
        self.needed.push(name.to_owned());
        self.may(name, schema)
    }

    /// One it can do without.
    #[must_use]
    pub fn may(mut self, name: &'static str, schema: Value) -> Fields {
        self.fields.insert(name.to_owned(), schema);
        self
    }

    pub fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": self.fields,
            "required": self.needed,
            "additionalProperties": false,
        })
    }

    pub fn all(&self) -> impl Iterator<Item = (&str, &Value, bool)> {
        let needs = |name: &str| self.needed.iter().any(|needed| needed == name);
        self.fields.iter().map(move |(name, schema)| (name.as_str(), schema, needs(name)))
    }

    /// What is wrong with an input, in words that say how it has to be.
    pub fn check(&self, input: &Value) -> Result<(), String> {
        let Some(input) = input.as_object() else {
            return Err("The input has to be a JSON object".to_owned());
        };
        let is_missing = |name: &&String| input.get(*name).is_none_or(Value::is_null);
        if let Some(missing) = self.needed.iter().find(is_missing) {
            let what = self.fields.get(missing).map_or_else(String::new, Value::to_string);
            return Err(format!("The input needs \"{missing}\": {what}"));
        }
        if let Some(odd) = input.keys().find(|name| !self.fields.contains_key(*name)) {
            let known: Vec<&str> = self.fields.keys().map(String::as_str).collect();
            return Err(format!("There is no \"{odd}\". It takes: {}", known.join(", ")));
        }
        Ok(())
    }
}

pub fn text(about: &str) -> Value {
    json!({"type": "string", "description": about})
}

pub fn number(about: &str) -> Value {
    json!({"type": "number", "description": about})
}

pub fn whole(about: &str) -> Value {
    json!({"type": "integer", "description": about})
}

pub fn flag(about: &str) -> Value {
    json!({"type": "boolean", "description": about})
}

pub fn one_of(about: &str, of: &[&str]) -> Value {
    json!({"type": "string", "enum": of, "description": about})
}

pub fn texts(about: &str) -> Value {
    json!({"type": "array", "items": {"type": "string"}, "description": about})
}

pub fn numbers(about: &str) -> Value {
    json!({"type": "array", "items": {"type": "number"}, "description": about})
}

/// What a tool was called with. A small model writes a number as a text, a list of one as that one, or
/// one as a list of it, and is understood all the same.
pub struct Input<'a>(pub &'a Value);

impl<'a> Input<'a> {
    pub fn get(&self, name: &str) -> Option<&'a Value> {
        self.0.get(name).filter(|v| !v.is_null())
    }

    pub fn text(&self, name: &str) -> Option<String> {
        let one = |v: &Value| match v {
            Value::String(text) => Some(text.trim().to_owned()),
            Value::Object(_) | Value::Array(_) => None,
            other => Some(other.to_string()),
        };
        match self.get(name)? {
            Value::Array(all) if all.len() == 1 => one(&all[0]),
            // `["1:5"]`, as a text.
            Value::String(text) if text.trim().starts_with("[\"") => {
                match serde_json::from_str::<Vec<String>>(text) {
                    Ok(all) if all.len() == 1 => Some(all[0].trim().to_owned()),
                    _ => Some(text.trim().to_owned()),
                }
            }
            v => one(v),
        }
        .filter(|text| !text.is_empty())
    }

    pub fn need(&self, name: &str) -> Result<String, String> {
        self.text(name).ok_or_else(|| format!("\"{name}\" is missing"))
    }

    pub fn number(&self, name: &str) -> Result<Option<f64>, String> {
        self.get(name)
            .map_or(Ok(None), |v| as_number(v).map(Some))
            .map_err(|_| format!("\"{name}\" has to be a number"))
    }

    /// A whole number of so many at the most, or `usual`.
    pub fn count(&self, name: &str, usual: usize, most: usize) -> Result<usize, String> {
        let n = self.number(name)?.unwrap_or(usual as f64);
        Ok((n.max(0.0) as usize).min(most))
    }

    pub fn flag(&self, name: &str) -> Option<bool> {
        match self.get(name)? {
            Value::Bool(yes) => Some(*yes),
            Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" => Some(true),
                "false" | "no" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn list(&self, name: &str) -> Vec<Value> {
        match self.get(name) {
            None => Vec::new(),
            Some(Value::Array(all)) => all.clone(),
            Some(Value::String(text)) => match serde_json::from_str(text) {
                Ok(Value::Array(all)) => all,
                _ if text.trim().is_empty() => Vec::new(),
                // `1:2, 1:3`: no name of a series is split, as those are looked for whole first.
                _ => vec![json!(text.trim())],
            },
            Some(one) => vec![one.clone()],
        }
    }

    pub fn texts(&self, name: &str) -> Vec<String> {
        let text = |v: Value| match v {
            Value::String(text) => text.trim().to_owned(),
            other => other.to_string(),
        };
        self.list(name).into_iter().map(text).collect()
    }

    pub fn numbers(&self, name: &str) -> Result<Vec<f64>, String> {
        let all = self.list(name);
        let all: Result<Vec<f64>, ()> = all.iter().map(as_number).collect();
        all.map_err(|()| format!("\"{name}\" has to be a list of numbers"))
    }
}

fn as_number(v: &Value) -> Result<f64, ()> {
    let n = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    };
    n.filter(|n| n.is_finite()).ok_or(())
}

// --- ids -------------------------------------------------------------------------------------

pub fn id_of(source: impl Into<MadeOf>) -> String {
    match source.into() {
        MadeOf::Series(key) => format!("{}:{}", key.file, key.series.0),
        MadeOf::Group(file, group) => format!("{file}:g{}", group.0),
        MadeOf::File(file) => file.to_string(),
    }
}

/// What an id says, whether there is that or not.
fn parsed(id: &str) -> Option<MadeOf> {
    let id = id.trim();
    let Some((file, rest)) = id.split_once(':') else {
        return Some(MadeOf::File(id.parse().ok()?));
    };
    let file: FileId = file.trim().parse().ok()?;
    let rest = rest.trim();
    Some(match rest.strip_prefix(['g', 'G']) {
        Some(group) => MadeOf::Group(file, GroupId(group.parse().ok()?)),
        None => MadeOf::Series(SeriesKey { file, series: SeriesId(rest.parse().ok()?) }),
    })
}

/// What the model means: by its id, or by its name where only one has that.
pub fn source_of(app: &App, id: &str) -> Result<MadeOf, String> {
    let there = |of: &MadeOf| match *of {
        MadeOf::Series(key) => app.info(key).is_some(),
        MadeOf::Group(file, group) => app.dataset(file).is_some_and(|ds| ds.group(group).is_some()),
        // What a script made is its one series.
        MadeOf::File(file) => app.file(file).is_some() || app.result(file).is_some(),
    };
    if let Some(of) = parsed(id) {
        return match of {
            MadeOf::File(file) if app.result(file).is_some() => {
                Ok(MadeOf::Series(SeriesKey { file, series: SeriesId(0) }))
            }
            of if there(&of) => Ok(of),
            _ => Err(format!("There is nothing with the id {id}. {}", HOW_IDS)),
        };
    }
    let named = |name: &str| name.trim().eq_ignore_ascii_case(id.trim());
    let mut found: Vec<MadeOf> = Vec::new();
    for f in &app.files {
        if named(&f.name()) || app.aliases.of(crate::names::Named::File(f.id)).is_some_and(named) {
            found.push(MadeOf::File(f.id));
        }
        let Some(ds) = &f.dataset else { continue };
        for s in &ds.series {
            let key = SeriesKey { file: f.id, series: s.id };
            let alias = app.aliases.of(crate::names::Named::Series(key));
            if named(&s.name) || alias.is_some_and(named) {
                found.push(key.into());
            }
        }
    }
    let results = app.post.results.iter().map(|d| d.key());
    found.extend(
        results.filter(|&key| named(app.series_name(key).without_ai().text())).map(MadeOf::from),
    );
    match found.as_slice() {
        [one] => Ok(*one),
        [] => Err(format!("There is nothing called \"{id}\". {HOW_IDS}")),
        many => {
            let ids: Vec<String> = many.iter().take(10).map(|&of| id_of(of)).collect();
            Err(format!("Several are called \"{id}\": {}. Say which by its id.", ids.join(", ")))
        }
    }
}

const HOW_IDS: &str = "Ids look like 1:12; find_series has those of the series there are.";

pub fn series_of(app: &App, id: &str) -> Result<SeriesKey, String> {
    only_series(source_of(app, id)?, id)
}

fn only_series(of: MadeOf, id: &str) -> Result<SeriesKey, String> {
    match of {
        MadeOf::Series(key) => Ok(key),
        MadeOf::Group(..) => Err(format!(
            "{id} is a group. This needs a series: find_series with \"group\" lists those in it."
        )),
        MadeOf::File(_) => {
            Err(format!("{id} is a file. This needs a series: find_series lists those in it."))
        }
    }
}

/// What an input names, at least one of it, and each with the id it was named by.
fn all_sources_of(app: &App, input: &Input, name: &str) -> Result<Vec<(MadeOf, String)>, String> {
    let named = |id: &str| source_of(app, id).map(|of| (of, id.trim().to_owned()));
    let mut all = Vec::new();
    for id in &input.texts(name) {
        match named(id) {
            Ok(one) => all.push(one),
            // `1:2, 1:3`
            Err(e) => match id.split(',').map(named).collect::<Result<Vec<_>, _>>() {
                Ok(some) if some.len() > 1 => all.extend(some),
                _ => return Err(e),
            },
        }
    }
    if all.is_empty() {
        return Err(format!("\"{name}\" has to name at least one series"));
    }
    Ok(all)
}

/// The series that an input names, at least one of them.
pub fn all_series_of(app: &App, input: &Input, name: &str) -> Result<Vec<SeriesKey>, String> {
    let all = all_sources_of(app, input, name)?;
    all.into_iter().map(|(of, id)| only_series(of, &id)).collect()
}

/// The same where a file or a group stands for the series in it, with their times or without: no
/// more than `most` of them.
pub fn series_within(
    app: &App,
    input: &Input,
    name: &str,
    times: bool,
    most: usize,
) -> Result<Vec<SeriesKey>, String> {
    let mut all = Vec::new();
    for (of, id) in all_sources_of(app, input, name)? {
        let (file, group) = match of {
            MadeOf::Series(key) => {
                all.push(key);
                continue;
            }
            MadeOf::Group(file, group) => (file, Some(group)),
            MadeOf::File(file) => (file, None),
        };
        let before = all.len();
        let within = app.dataset(file).into_iter().flat_map(|ds| &ds.series);
        let within = within.filter(|s| s.dtype.is_plottable() && (times || !s.is_master));
        let within = within.filter(|s| group.is_none() || s.group == group);
        all.extend(within.map(|s| SeriesKey { file, series: s.id }));
        if all.len() == before {
            return Err(format!("There is no series with numbers in {id}"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    all.retain(|key| seen.insert(*key));
    match all.len() {
        n if n > most => Err(format!(
            "Those are {n} series. Name the ones you need, {most} at the most: find_series lists \
             them."
        )),
        _ => Ok(all),
    }
}

/// The result that an input names.
pub fn result_of(app: &App, id: &str) -> Result<FileId, String> {
    let is = |file: FileId| app.result(file).map(|d| d.id);
    let found = source_of(app, id).ok().and_then(|of| is(of.file()));
    found.ok_or_else(|| {
        let there: Vec<String> = app.post.results.iter().map(|d| id_of(d.key())).collect();
        let there = match there.is_empty() {
            true => "no script made anything yet".to_owned(),
            false => format!("there are {}", there.join(", ")),
        };
        format!("{id} is not what a script made: {there}")
    })
}

/// What a series is called for the user, or its id where there is none.
pub fn called(app: &App, id: &str) -> String {
    match source_of(app, id) {
        Ok(MadeOf::Series(key)) => app.series_name(key).without_ai().text().to_owned(),
        Ok(of) => app.source_name(of).text().to_owned(),
        Err(_) => id.to_owned(),
    }
}

/// Several of them: the first few by their names.
pub fn all_called(app: &App, ids: &[String]) -> String {
    let names: Vec<String> = ids.iter().take(3).map(|id| called(app, id)).collect();
    match ids.len() {
        0 => tr!("ai-nothing").to_owned(),
        n if n > 3 => tr!("ai-and-more", names = names.join(", "), n = n - 3),
        _ => names.join(", "),
    }
}

/// What a tool says after what it does, where that is shown on the map as well.
fn and_on_the_map(input: &Input) -> String {
    match input.flag("on_map") {
        Some(true) => format!(", {}", tr!("ai-does-and-map")),
        _ => String::new(),
    }
}

// --- numbers ---------------------------------------------------------------------------------

/// A value as the model is told it: with the digits that say something, or nothing where it is no
/// number.
pub fn value(v: f64) -> Value {
    rounded(v, 6)
}

/// A time, which may be one since 1970.
pub fn time(t: f64) -> Value {
    rounded(t, 11)
}

fn rounded(v: f64, digits: usize) -> Value {
    if !v.is_finite() {
        return Value::Null;
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return json!(v as i64);
    }
    let short: f64 = format!("{v:.digits$e}").parse().unwrap_or(v);
    match short.fract() == 0.0 && short.abs() < 1e15 {
        true => json!(short as i64),
        false => json!(short),
    }
}

/// So many characters of what a tool returns are given to the model, and no more.
pub const MOST: usize = 30_000;

/// A text that is not longer than that, and says so where it was.
pub fn cut(text: String) -> String {
    if text.len() <= MOST {
        return text;
    }
    let mut end = MOST;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n[Cut here: these are {MOST} of {} characters. Ask for less of it.]",
        &text[..end],
        text.len()
    )
}

/// What the user says of each tool in `tools.json`.
pub type Rules = HashMap<String, Rule>;

/// Whether a tool can be called.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rule {
    /// What was chosen in the menu beside the model decides.
    #[default]
    Default,
    /// The AI does not know of it.
    Off,
    /// The user is asked every time.
    Ask,
    /// It never asks.
    Allow,
}

// --- on another thread -------------------------------------------------------------------------

/// Do what takes long away from the thread of the UI.
pub fn job(app: &App, work: impl FnOnce() -> Result<Returned, String> + Send + 'static) -> Step {
    let (to, from) = std::sync::mpsc::channel();
    app.jobs.spawn_quietly(move |_| {
        // A panic is a bug, but must not leave the AI waiting for ever.
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
        let _ =
            to.send(done.unwrap_or_else(|_| Err("This failed: a bug of the viewer".to_owned())));
    });
    Step::Later(Later::new(move |_| from.try_recv().ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_is_understood_however_it_is_written() {
        let input = json!({
            "a": "1:5", "b": ["1:5"], "c": "[\"1:5\"]", "d": " 1:5 ", "none": null, "empty": " ",
            "two": "[\"1:5\", \"1:6\"]", "number": 5, "code": "[x for x in y]",
        });
        let input = Input(&input);
        for name in ["a", "b", "c", "d"] {
            assert_eq!(input.text(name).as_deref(), Some("1:5"), "{name}");
            assert_eq!(input.texts(name), ["1:5"], "{name}");
        }
        assert_eq!((input.text("none"), input.text("empty")), (None, None));
        assert_eq!(input.text("number").as_deref(), Some("5"));
        // Nothing is lost of what is no list of one.
        assert_eq!(input.text("two").as_deref(), Some("[\"1:5\", \"1:6\"]"));
        assert_eq!(input.texts("two"), ["1:5", "1:6"]);
        assert_eq!(input.text("code").as_deref(), Some("[x for x in y]"));
    }
}
