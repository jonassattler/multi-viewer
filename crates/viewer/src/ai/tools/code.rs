//! The tools with which the AI writes: code that it tries something with, scripts, and what it is to
//! remember. The user allows each before it is done, and sees the text that is meant.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tsmodel::{DatasetHandle, TimeData};

use super::data::Samples;
use super::read::brief;
use super::ui::{run_script, with_scripts, ON_MAP};
use super::{
    all_called, and_on_the_map, called, flag, id_of, one_of, series_of, series_within, text, texts,
    whole, Fields, Input, Kind, Returned, Step, Tool,
};
use crate::ai::own::Own;
use crate::ai::run::{self, End, Job, Ran, Stop};
use crate::ai::{label, store};
use crate::app::App;
use crate::files::{replace, SeriesKey};
use crate::post::{self, MadeOf, ScriptKind, DRAFT};
use crate::tr;

const KINDS: [&str; 4] = ["highlights", "timeseries", "analysis", "kpi"];

/// So long Python can run unless the AI says otherwise, and at the most.
const USUAL: usize = 60;
const LONGEST: usize = 900;

/// So many pictures that a run made are shown, each of so many bytes at the most.
const PICTURES: usize = 3;
const PICTURE: u64 = 4 << 20;

pub const WRITE_SCRIPT: &str = "write_script";
const RUN_PYTHON: &str = "run_python";
const SAVE_KNOWLEDGE: &str = "save_knowledge";

pub static TOOLS: &[Tool] = &[
    Tool {
        name: "how_to_write_scripts",
        kind: Kind::Read,
        always: false,
        about: "All there is to know of writing a script of a kind: what it declares, what it is \
                given, what it returns, with examples. Read it before you write one that is not \
                simple.",
        input: || Fields::none().need("kind", one_of("Which kind", &KINDS)),
        says: |_, input| {
            let kind = input.text("kind").unwrap_or_default();
            tr!("ai-does-guide", kind = kind)
        },
        run: |_, input| {
            let kind = kind_of(input)?.folder();
            let of = |name: &str| post::STANDARD.iter().find(|(n, _)| *n == name).map(|(_, t)| *t);
            let own = of(&format!("{kind}/README.md")).unwrap_or_default();
            Ok(Step::Done(format!("{own}\n\n{}", of("README.md").unwrap_or_default()).into()))
        },
    },
    Tool {
        name: WRITE_SCRIPT,
        kind: Kind::Code,
        always: false,
        about: "Writes a script of your own, for what none of the scripts there are can do with its \
                settings, alone or one after another, and whenever the user asks you to write a script. Look with \
                list_scripts for the kind first: a label of your own, a place for it, a limit or a \
                least duration is a setting. It is a draft that is used like any other script: \
                run_script runs it by the key this returns. The user is shown the code and allows it. To keep \
                it, they click {save_script} under it in the chat, which you cannot do for them. Write \
                the same name again to change it.\n\
                A script has a docstring that says what it does, NAME = \"...\", SETTINGS = {\"limit\": \
                20.0} with the usual values of what can be set, and def process(series, limit): an \
                argument for each setting. series.values and series.time are numpy arrays (NaN where \
                there is no value), series.unit, series.name and series.at(times) are there too; an \
                argument named dataset is the whole file: dataset[\"Name\"], dataset.find(\"eng*\"). \
                It sees the file it runs on and no other: compare files with run_python, and mark \
                what you find. It returns\n\
                - highlights: a list of {\"x\": time or (from, to), \"y\": value or (from, to), \
                \"label\": \"short\", \"note\": \"longer\"}, with x or y or both. \"color\" only \
                where colours tell kinds apart: a whole number, the same for all of a kind, a name \
                as \"Dark Blue\" or \"#FF8800\". Of a group or a file they are times, x alone\n\
                - timeseries: an array as long as series.values, or {\"values\", \"time\", \"unit\"}, \
                of a group or a file always with \"time\"\n\
                - analysis: {\"x\", \"y\", \"x_label\", \"x_unit\", \"label\", \"unit\"}, or \
                {\"edges\", \"counts\", ...}, or a heat map {\"x\", \"y\", \"z\", ...}\n\
                - kpi: {\"Largest\": (12.5, \"km/h\"), ...}\n\
                It runs on a series, or with INPUT = \"group\", \"file\", \"group or file\" or \
                \"series, group or file\" on those. Values that are no numbers it gets with TAKES = \
                \"text\", \"records\", \"complex\" or \"anything\". For a calculation with several \
                series there is timeseries/Standard Tools/expression.\n\
                how_to_write_scripts has the rest. Put what somebody may want to change into \
                SETTINGS, and raise ValueError(\"...\") where it cannot be done.",
        input: || {
            Fields::none()
                .need("kind", one_of("What it makes", &KINDS))
                .need("why_none_fits", text(
                    "Which script comes closest, and what it cannot do, in a sentence for the user; or \
                     that they asked for one of their own",
                ))
                .need("name", text("Its file, as long_stops: small letters, digits and _"))
                .need("code", text("All of its Python source"))
        },
        says: |_, input| {
            let kind = input.text("kind").unwrap_or_default();
            tr!("ai-does-write", kind = kind, name = input.text("name").unwrap_or_default())
        },
        run: write_script,
    },
    Tool {
        name: RUN_PYTHON,
        kind: Kind::Code,
        always: false,
        about: "Runs Python with the user's interpreter, to reckon something that no other tool and \
                no script does, or to try something out. Nothing of it is shown in the viewer: what \
                the user is to see there is made with run_script. The samples come from the viewer: name what you need in \
                \"series\", as [\"1:12\"] or all of a file, [\"1\"], and in the code \
                series[\"1:12\"] or series[\"1\"][\"Its name\"] has .values and .time (numpy arrays, \
                NaN where there is no value), .unit, .time_unit and .name; np is numpy. Do not read a \
                file that is open yourself: units, texts and times in it are easily taken wrong. \
                What it prints is returned, and the value of the last line. It runs in a \
                folder of this chat: files stay there for the next run, variables do not. Pictures \
                (PNG) that it writes there are shown to the user.",
        input: || {
            Fields::none()
                .need("purpose", text(
                    "What it is for, in a few words for the user, as \"Count the gaps in the speed\"",
                ))
                .need("code", text("The Python code"))
                .may("series", texts(
                    "Ids of what the code uses: series as [\"1:12\"], or files and groups for all in them, as [\"1\"]",
                ))
                .may("seconds", whole("Stop it after so long: 60, up to 900"))
        },
        says: |app, input| {
            let purpose = input.text("purpose").unwrap_or_else(|| tr!("ai-something").to_owned());
            match input.texts("series").as_slice() {
                [] => tr!("ai-does-python", purpose = purpose),
                of => tr!("ai-does-python-on", of = all_called(app, of), purpose = purpose),
            }
        },
        run: run_python,
    },
    Tool {
        name: "mark",
        kind: Kind::Ui,
        always: false,
        about: "Marks times of a series that you know already, in its plots and on the map, as \
                highlights with an AI label: what you found with run_python, or by comparing two \
                files. It marks an analysis, too, such as a frequency in a spectrum. Where a script can \
                find them run that instead: the user can change its settings then. Returns what is \
                marked, with where it was.",
        input: || {
            Fields::none()
                .need("series", text("Id of the series that is marked, as 1:12"))
                .need("marks", json!({
                    "type": "array",
                    "description": "One for each: \"at\" a time (of an analysis, a place on its x \
                                    axis), or \"from\" one \"to\" another",
                    "items": {
                        "type": "object",
                        "properties": {
                            "at": {"type": "number"},
                            "from": {"type": "number"},
                            "to": {"type": "number"},
                            "value": {"type": "number", "description": "With \"at\": how high the \
                                      point is, in the unit of the series, and its label beside it. \
                                      Without it is a line over the whole height"},
                            "label": {"type": "string", "description": "In a word or two"},
                            "note": {"type": "string", "description": "What else there is to say"},
                        },
                    },
                }))
                .need("name", text("What all of them are, as \"Hotter than run A\""))
                .may("on_map", flag(ON_MAP))
        },
        says: |app, input| {
            let of = called(app, &input.text("series").unwrap_or_default());
            let name = input.text("name").unwrap_or_default();
            let n = input.list("marks").len();
            tr!("ai-does-mark", n = n, of = of, name = name) + &and_on_the_map(input)
        },
        run: mark,
    },
    Tool {
        name: SAVE_KNOWLEDGE,
        kind: Kind::Talk,
        always: true,
        about: "Writes into the knowledge base, which you are told of in every chat: only what the \
                user asked you to remember, or agreed to have kept. The user is shown the text and \
                allows it. Add to the file that is about the same, if there is one. Say for which files \
                or signals it holds, with their names between backticks, as `n_mot`: by those the viewer \
                finds it when such a file is open.",
        input: || {
            Fields::none()
                .need("file", text("Its name by what it is about, as signals.md"))
                .need("text", text(
                    "The text, as Markdown. A new file begins with a line that says what it is about",
                ))
                .may("replace", super::flag(
                    "Put it in the place of all that is in the file. Otherwise it is added at the end",
                ))
        },
        says: |app, input| {
            let file = input.text("file").unwrap_or_default();
            let folder = app.settings.ai.folder();
            let there = store::knowledge_file(&folder, &file).is_ok_and(|path| path.exists());
            match (there, input.flag("replace")) {
                (true, Some(true)) => tr!("ai-does-note-anew", file = file),
                (true, _) => tr!("ai-does-note-add", file = file),
                _ => tr!("ai-does-note", file = file),
            }
        },
        run: |app, input| {
            let folder = app.settings.ai.folder();
            let (file, text) = (input.need("file")?, input.need("text")?);
            let anew = input.flag("replace") == Some(true);
            let name = store::write_knowledge(&folder, &file, &text, anew)?;
            Ok(json!({"saved": name}).into())
        },
    },
];

/// What is wrong with what is to be written, which is told before the user is asked anything.
pub fn wrong(tool: &str, app: &App, input: &Input) -> Result<(), String> {
    match tool {
        WRITE_SCRIPT => {
            kind_of(input)?;
            file_name(&input.need("name")?)?;
            let code = input.need("code")?;
            let has = |begins: &str| code.lines().any(|line| line.starts_with(begins));
            if !has("def process(") {
                return Err(
                    "The code needs a function process(series, …) that is not in another".into()
                );
            }
            if !has("NAME") {
                return Err("The code needs NAME = \"…\": what the viewer calls it".into());
            }
            Ok(())
        }
        RUN_PYTHON => series_for_code(app, input).map(|_| ()),
        SAVE_KNOWLEDGE => {
            store::knowledge_file(&app.settings.ai.folder(), &input.need("file")?).map(|_| ())
        }
        _ => Ok(()),
    }
}

// --- scripts -------------------------------------------------------------------------------------

/// The kind of script that a call names.
pub fn kind_of(input: &Input) -> Result<ScriptKind, String> {
    let kind = input.need("kind")?;
    let kind = kind.trim().to_ascii_lowercase();
    // What a small model takes for the same.
    let folder = match kind.as_str() {
        "highlight" => "highlights",
        "time_series" | "time series" => "timeseries",
        "kpis" => "kpi",
        kind => kind,
    };
    ScriptKind::of_folder(folder)
        .ok_or_else(|| format!("There is no kind {kind}: there are {}", KINDS.join(", ")))
}

/// The name of a script's file, without its ending.
fn file_name(name: &str) -> Result<String, String> {
    let name = name.trim().trim_end_matches(".py");
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if name.is_empty() || name.len() > 60 || !name.chars().all(plain) || name.starts_with('_') {
        return Err(format!(
            "\"{name}\" is no name for a script: use letters, digits and _, and begin with a letter"
        ));
    }
    Ok(name.to_owned())
}

/// The key of the draft that a call of [`WRITE_SCRIPT`] writes in a chat.
pub fn draft_of(chat: &str, input: &Input) -> Option<String> {
    let name = file_name(&input.text("name")?).ok()?;
    Some(format!("{DRAFT}{}/{chat}/{name}", kind_of(input).ok()?.folder()))
}

/// Write a draft, with who wrote it, and have the scripts read.
fn write_draft(app: &mut App, key: &str, code: &str) -> Result<(), String> {
    let model = app.ai.model(&app.settings.ai).map(|m| m.label().to_owned());
    let by = format!("{}, {}", model.as_deref().unwrap_or("an AI"), crate::ai::today());
    let path = app.script_file(key);
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(""))).map_err(failed)?;
    replace(&path, label::marked(code, &by).as_bytes()).map_err(failed)?;
    app.ai.saved.remove(key);
    // Though its size and its time may be those it had.
    app.read_scripts();
    Ok(())
}

fn write_script(app: &mut App, input: &Input) -> Result<Step, String> {
    wrong(WRITE_SCRIPT, app, input)?;
    let key = draft_of(&app.ai.current, input).ok_or("It has no name")?;
    // Not trimmed, but for lines before the first one.
    let code = input.get("code").and_then(Value::as_str).unwrap_or_default();
    write_draft(app, &key, code.trim_start_matches(['\n', '\r']))?;
    with_scripts(app, move |app| {
        let script = app.post.script(&key).ok_or_else(|| match &app.post.registry {
            post::Registry::Failed(e) => {
                format!("It is written, but no script can be read: {}", why(e))
            }
            _ => "It is written, but it is not among the scripts".to_owned(),
        })?;
        match &script.error {
            Some(e) => Err(format!("It cannot be used as it is: {}", why(e))),
            None => Ok(super::read::script_told(app, script, false).into()),
        }
    })
}

/// So many times are marked at once at the most.
const MARKS: usize = 1000;

/// Marks are what a script made as well, one that has them written in it: so they are listed, shown,
/// saved, labelled and taken back like all others.
fn mark(app: &mut App, input: &Input) -> Result<Step, String> {
    let on = series_of(app, &input.need("series")?)?;
    let name = input.need("name")?;
    let marks = input.list("marks").iter().map(mark_of).collect::<Result<Vec<_>, _>>()?;
    if marks.is_empty() || marks.len() > MARKS {
        return Err(format!("\"marks\" has to have from 1 to {MARKS} of them"));
    }
    // Text in JSON is text in Python too.
    let quoted = |text: &str| json!(text).to_string();
    let code = format!(
        "{}\n\nNAME = {}\nINPUT = \"any\"\n\nMARKS = [\n{}]\n\n\ndef process(series):\n    return MARKS\n",
        quoted("Times that an AI marked: they are in the script as they are."),
        quoted(&name),
        marks.concat()
    );
    let folder = format!("{DRAFT}{}/{}", ScriptKind::Highlight.folder(), app.ai.current);
    let free = |key: &String| !app.script_file(key).exists();
    let key = (1..).map(|n| format!("{folder}/marks_{n}")).find(free).unwrap_or_default();
    write_draft(app, &key, &code)?;
    let on_map = input.flag("on_map") == Some(true);
    with_scripts(app, move |app| {
        run_script(
            app,
            &Input(&json!({"script": key, "on": [id_of(on)], "limit": MARKS, "on_map": on_map})),
        )
    })
}

/// A mark as a line of Python.
fn mark_of(mark: &Value) -> Result<String, String> {
    let mark = Input(mark);
    let x = match (mark.number("at")?, mark.number("from")?, mark.number("to")?) {
        (_, Some(from), Some(to)) if from < to => format!("({from:?}, {to:?})"),
        (_, Some(from), Some(to)) if from > to => {
            return Err(format!("A mark from {from} to {to} ends before it begins"));
        }
        (_, Some(at), Some(_)) | (Some(at), None, None) => format!("{at:?}"),
        _ => return Err("A mark needs \"at\", or \"from\" and \"to\"".to_owned()),
    };
    let mut out = format!("    {{\"x\": {x}");
    if let Some(value) = mark.number("value")? {
        if x.starts_with('(') {
            return Err("A \"value\" goes with \"at\", and not with \"from\" and \"to\"".to_owned());
        }
        out.push_str(&format!(", \"y\": {value:?}"));
    }
    for what in ["label", "note"] {
        if let Some(text) = mark.text(what).filter(|text| !text.is_empty()) {
            out.push_str(&format!(", \"{what}\": {}", json!(text)));
        }
    }
    out.push_str("},\n");
    Ok(out)
}

/// Why a script fails, with where.
fn why(failure: &post::Failure) -> String {
    format!("{}\n{}", failure.text, failure.detail).trim().to_owned()
}

// --- Python ----------------------------------------------------------------------------------------

/// A series that the code is given: where it is read from, and what the code is told of it.
struct Given {
    handle: Arc<DatasetHandle>,
    key: SeriesKey,
    told: Value,
}

fn given(app: &App, key: SeriesKey) -> Result<Given, String> {
    let handle = app.handle_of(key.file);
    let handle = handle.ok_or_else(|| format!("{} is not there yet", id_of(key)))?;
    let of = brief(app, key);
    let text = |name: &str| of.get(name).cloned().unwrap_or_else(|| json!(""));
    let dataset = app.dataset(key.file);
    let base = dataset.and_then(|ds| ds.time_base(ds.series(key.series)?.time_base));
    let told = json!({
        "id": id_of(key),
        "name": text("name"),
        "alias": text("alias"),
        "unit": text("unit"),
        "time_unit": base.map_or_else(String::new, |b| b.unit.label().to_owned()),
        "file": app.source_name(MadeOf::File(key.file)).without_ai().text(),
    });
    Ok(Given { handle, key, told })
}

/// Numbers as numpy reads them from a file.
fn npy(values: impl ExactSizeIterator<Item = f64>) -> Vec<u8> {
    let mut header =
        format!("{{'descr': '<f8', 'fortran_order': False, 'shape': ({},), }}", values.len());
    // What comes after it begins at a multiple of 64.
    while !(10 + header.len() + 1).is_multiple_of(64) {
        header.push(' ');
    }
    header.push('\n');
    let mut out = Vec::with_capacity(10 + header.len() + 8 * values.len());
    out.extend_from_slice(b"\x93NUMPY\x01\x00");
    out.extend_from_slice(&(header.len() as u16).to_le_bytes());
    out.extend_from_slice(header.as_bytes());
    out.extend(values.flat_map(f64::to_le_bytes));
    out
}

impl Given {
    /// Write its samples for Python, and say where they are.
    fn write(mut self, folder: &Path) -> Result<Value, String> {
        let id = id_of(self.key);
        let s = Samples::read(&self.handle, self.key.series).map_err(|e| format!("{id}: {e}"))?;
        let mut files = serde_json::Map::new();
        for what in ["time", "values"] {
            let name = format!("{}_{what}.npy", id.replace(':', "_"));
            let n = s.len();
            let bytes = match (what, &s.x) {
                ("values", _) => npy((0..n).map(|i| s.y[i])),
                (_, TimeData::Explicit(x)) => npy(x[..n].iter().copied()),
                _ => npy((0..n).map(|i| s.x(i))),
            };
            std::fs::write(folder.join(&name), bytes).map_err(|e| format!("{name}: {e}"))?;
            files.insert(what.to_owned(), json!(name));
        }
        self.told["files"] = Value::Object(files);
        Ok(self.told)
    }
}

/// The folder in which the AI runs Python in this chat.
fn scratch(app: &App) -> Result<PathBuf, String> {
    let folder = app.settings.ai.folder().join("scratch").join(&app.ai.current);
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    Ok(folder)
}

/// Do something with Python on another thread, which can be stopped.
fn python_job(
    app: &App,
    work: impl FnOnce(&Stop) -> Result<Returned, String> + Send + 'static,
) -> Step {
    let stop = Stop::default();
    let stops = stop.clone();
    match super::job(app, move || work(&stop)) {
        Step::Later(later) => Step::Later(later.or_stop(move |_| stops.stop())),
        done => done,
    }
}

/// So many series, and so many samples of them, are written for one run at the most.
const SERIES: usize = 300;
const SAMPLES: u64 = 100_000_000;

/// The series that code is given: those it is said to use, and those it does.
fn series_for_code(app: &App, input: &Input) -> Result<Vec<SeriesKey>, String> {
    let mut keys = match input.texts("series").is_empty() {
        true => Vec::new(),
        false => series_within(app, input, "series", true, SERIES)?,
    };
    let code = input.get("code").and_then(Value::as_str).unwrap_or_default();
    for id in named_in(code) {
        // What it names wrongly is told by Python, with the line it is in.
        let one = json!({"series": [id]});
        let more = series_within(app, &Input(&one), "series", true, SERIES).unwrap_or_default();
        for key in more {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    let samples = keys.iter().filter_map(|&key| app.info(key)).map(|s| s.len).sum::<u64>();
    if samples > SAMPLES {
        return Err(format!(
            "That are {samples} samples, and {SAMPLES} can be given at once. Name fewer series."
        ));
    }
    Ok(keys)
}

/// What is between the quotes of every `series["…"]` in some code.
fn named_in(code: &str) -> Vec<&str> {
    let begins = code.split("series[").skip(1);
    let mut all: Vec<&str> = begins
        .filter_map(|rest| {
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            rest[1..].split_once(quote).map(|(name, _)| name)
        })
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// What is said to code that opens a file which is open in the viewer: that has its samples already,
/// and has worked out where they begin and what their times are.
fn reads_open_file(app: &App, code: &str) -> Option<String> {
    let file = app.files.iter().find(|f| {
        let path = f.path.to_string_lossy();
        f.dataset.is_some() && (code.contains(&*path) || code.contains(&path.replace('\\', "\\\\")))
    })?;
    Some(format!(
        "[{} is open in the viewer. Next time give \"series\": [\"{1}\"] and take \
         series[\"{1}\"][\"Its name\"].values and .time, instead of reading the file: what is \
         no sample in it, as a line of units, is left out there.]",
        file.name(),
        file.id
    ))
}

fn run_python(app: &mut App, input: &Input) -> Result<Step, String> {
    let keys = series_for_code(app, input)?;
    let given = keys.into_iter().map(|key| given(app, key)).collect::<Result<Vec<_>, _>>()?;
    let seconds = input.count("seconds", USUAL, LONGEST)?.max(1);
    let code = input.get("code").and_then(Value::as_str).unwrap_or_default().to_owned();
    let hint = reads_open_file(app, &code);
    let folder = scratch(app)?;
    let (python, without) = (app.settings.post.python.clone(), app.settings.ai.key_variable());
    Ok(python_job(app, move |stop| {
        let series =
            given.into_iter().map(|of| of.write(&folder)).collect::<Result<Vec<_>, _>>()?;
        // What it ran stays there to be read, each by a name of its own.
        let name = (1..).map(|n| format!("run_{n}.py")).find(|name| !folder.join(name).exists());
        let name = name.unwrap_or_default();
        std::fs::write(folder.join(&name), code).map_err(|e| format!("{name}: {e}"))?;
        let before = listed(&folder);
        let job = Job {
            python,
            does: "code",
            given: json!({"file": name, "series": series}),
            folder: folder.clone(),
            most: Duration::from_secs(seconds as u64),
            without,
        };
        let ran = run::run(&job, stop)?;
        let new: Vec<String> = listed(&folder)
            .into_iter()
            .filter(|is| !is.0.starts_with("__pycache__") && !before.contains(is))
            .map(|(name, ..)| name)
            .collect();
        let mut told = told(&ran, &new);
        if let Some(hint) = hint {
            told.push_str("\n\n");
            told.push_str(&hint);
        }
        if !ran.is_well() {
            return Err(told);
        }
        let is_png = |name: &&String| name.to_ascii_lowercase().ends_with(".png");
        let small = |path: &PathBuf| std::fs::metadata(path).is_ok_and(|m| m.len() <= PICTURE);
        let pictures = new.iter().filter(is_png).map(|name| folder.join(name)).filter(small);
        let pictures =
            pictures.filter_map(|path| std::fs::read(path).ok()).take(PICTURES).collect();
        Ok(Returned { text: told, pictures })
    }))
}

/// The files in a folder, with what changes when one is written.
fn listed(folder: &Path) -> Vec<(String, u64, Option<std::time::SystemTime>)> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<_> = entries
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((e.file_name().to_string_lossy().into_owned(), m.len(), m.modified().ok()))
        })
        .collect();
    all.sort();
    all
}

/// What came of a run, for the model and for the user who opens its line.
fn told(ran: &Ran, new: &[String]) -> String {
    let mut out = ran.out.trim_end().to_owned();
    let mut add = |text: String| {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&text);
    };
    if !ran.err.trim().is_empty() {
        add(format!("[Errors and warnings]\n{}", ran.err.trim_end()));
    }
    let seconds = ran.took.as_secs_f64();
    match ran.end {
        End::Itself(Some(0)) => {}
        End::Itself(Some(code)) => add(format!("[It ended with the code {code}]")),
        End::Itself(None) => {
            add("[The system ended it, as it does with what needs too much memory]".into())
        }
        End::TookTooLong => add(format!(
            "[It was stopped after {seconds:.0} s. Do less, or give it more \"seconds\"]"
        )),
        End::Stopped => add("[The user stopped it]".into()),
    }
    if !new.is_empty() {
        add(format!("[New files in its folder: {}]", new.join(", ")));
    }
    if out.is_empty() {
        out = "[It printed nothing]".to_owned();
    }
    out
}

/// Call a tool of the user's.
pub fn run_own(app: &App, tool: &Own, input: &Input) -> Result<Step, String> {
    let job = Job {
        python: app.settings.post.python.clone(),
        does: "tool",
        given: json!({"file": tool.file, "input": input.0}),
        folder: scratch(app)?,
        most: Duration::from_secs(LONGEST as u64),
        without: app.settings.ai.key_variable(),
    };
    Ok(python_job(app, move |stop| {
        let ran = run::run(&job, stop)?;
        match ran.is_well() {
            // What it printed is for whoever wrote it, and is not what it returned.
            true => Ok(super::cut(ran.out).into()),
            false => Err(told(&Ran { out: String::new(), ..ran }, &[])),
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_array_is_written_as_numpy_does() {
        let bytes = npy([1.0, f64::NAN, -2.5].into_iter());
        assert_eq!(&bytes[..8], b"\x93NUMPY\x01\x00");
        let long = usize::from(u16::from_le_bytes([bytes[8], bytes[9]]));
        assert_eq!((10 + long) % 64, 0);
        let header = std::str::from_utf8(&bytes[10..10 + long]).unwrap();
        assert!(header.contains("'shape': (3,)") && header.ends_with('\n'), "{header}");
        assert_eq!(bytes.len(), 10 + long + 24);
        assert_eq!(bytes[10 + long..10 + long + 8], 1.0f64.to_le_bytes());
    }

    #[test]
    fn a_draft_has_a_name_that_is_nowhere_else() {
        let of =
            |kind: &str, name: &str| draft_of("c", &Input(&json!({"kind": kind, "name": name})));
        assert_eq!(of("highlights", "long_stops.py").unwrap(), "draft:highlights/c/long_stops");
        assert_eq!(of("time_series", "a").unwrap(), "draft:timeseries/c/a");
        for name in ["../a", "a/b", "_a", "", "a b", ".a", "C:a"] {
            assert_eq!(of("kpi", name), None, "{name}");
        }
        assert_eq!(of("scripts", "a"), None);
    }

    #[test]
    fn what_came_of_a_run_is_told() {
        let ran = |end, out: &str, err: &str| Ran {
            end,
            out: out.into(),
            err: err.into(),
            took: Duration::from_secs(3),
        };
        let well = End::Itself(Some(0));
        assert_eq!(told(&ran(well, "1\n", ""), &[]), "1");
        assert_eq!(told(&ran(well, "", ""), &[]), "[It printed nothing]");
        let files = ["a.csv".to_owned()];
        assert_eq!(told(&ran(well, "", ""), &files), "[New files in its folder: a.csv]");
        let late = told(&ran(End::TookTooLong, "1", "w"), &[]);
        assert!(
            late.starts_with("1\n\n[Errors and warnings]\nw\n\n[It was stopped after 3 s"),
            "{late}"
        );
    }
}
