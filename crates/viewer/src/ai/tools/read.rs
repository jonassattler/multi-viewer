//! The tools that look at what is open, and change nothing.

use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Map, Value};
use tsmodel::{Dataset, Item, MetaValue, Metadata, Quantity, TimeBaseId};

use super::data::{rows, statistics, texts, Places, Samples};
use super::ui::{lines_of, mode_of, plot_id};
use super::{
    all_called, all_series_of, called, cut, flag, id_of, job, number, numbers, one_of, result_of,
    source_of, text, value, whole, Fields, Input, Kind, Later, Returned, Step, Tool,
};
use crate::ai::store;
use crate::app::{App, Selection};
use crate::files::{FileId, SeriesKey, Status};
use crate::geo::{PathKey, Where};
use crate::i18n::{self, Spoken};
use crate::names::{Name, Named};
use crate::post::made::{unit_text, Shape, Span};
use crate::post::{self, Derived, MadeOf, Range, Registry, Script, ScriptKind};
use crate::search::Pattern;
use crate::tab::Tab;
use crate::tr;
use crate::units;

const FROM: &str = "Only from this time on, in the time of the series";
const TO: &str = "Only up to this time";

pub const LIST_SCRIPTS: &str = "list_scripts";

pub static TOOLS: &[Tool] = &[
    Tool {
        name: "get_state",
        kind: Kind::Read,
        always: false,
        about: "What is open in the viewer now: files, the open tab, what is plotted and selected, \
                the time window, what scripts made, what is on the map and on the pages. The user's \
                messages come with this already: call it only to see what changed since.",
        input: Fields::none,
        says: |_, _| tr!("ai-does-look").to_owned(),
        run: |app, _| Ok(state(app).into()),
    },
    Tool {
        name: "find_series",
        kind: Kind::Read,
        always: false,
        about: "Finds time series (channels, signals) by a part of their name or alias. Several \
                words all have to be in it, in any order; * stands for anything. Without a query it \
                lists all there are, in pages.",
        input: || {
            Fields::none()
                .may("query", text("What to look for in the names"))
                .may("within", text("Id of a file (1) or a group (1:g3), to look only in that"))
                .may("offset", whole("Leave out so many of those found, for the next page"))
                .may("limit", whole("So many at the most: 50, unless said otherwise"))
        },
        says: |app, input| {
            let within = input.text("within").map(|id| called(app, &id));
            match (input.text("query"), within) {
                (Some(query), Some(within)) => {
                    tr!("ai-does-find-in", query = query, within = within)
                }
                (Some(query), None) => tr!("ai-does-find", query = query),
                (None, Some(within)) => tr!("ai-does-list-in", within = within),
                (None, None) => tr!("ai-does-list").to_owned(),
            }
        },
        run: |app, input| find_series(app, input).map(Step::from),
    },
    Tool {
        name: "describe",
        kind: Kind::Read,
        always: false,
        about: "Everything the file says about a file, a group, a series or a result: units, \
                comments, metadata, how it was sampled, what its values stand for, where it was \
                recorded, and how the user has it shown.",
        input: || Fields::none().need("id", text("Id of a file (1), a group (1:g3) or a series (1:12)")),
        says: |app, input| {
            tr!("ai-does-describe", of = called(app, &input.text("id").unwrap_or_default()))
        },
        run: describe,
    },
    Tool {
        name: "statistics",
        kind: Kind::Read,
        always: false,
        about: "The key figures of one or more series, or of a part of them: least and most and \
                when those were (and where, if a position is known), mean, std, rms, percentiles, \
                how often it was sampled, and gaps.",
        input: || {
            Fields::none()
                .need("series", super::texts(
                    "Ids of the series, as [\"1:12\"], or of a file or a group for all in it, as [\"1\"]",
                ))
                .may("from", number(FROM))
                .may("to", number(TO))
        },
        says: |app, input| {
            tr!("ai-does-figures", of = all_called(app, &input.texts("series")))
        },
        run: |app, input| {
            let keys = super::series_within(app, input, "series", false, 50)?;
            let (from, to) = (input.number("from")?, input.number("to")?);
            let of = keys.iter().map(|&key| Of::new(app, key)).collect::<Result<Vec<_>, _>>()?;
            Ok(job(app, move || {
                let all = of.iter().map(|of| of.told(|s, out| {
                    let which = s.within(from, to);
                    let Value::Object(found) = statistics(s, &which) else { return };
                    out.extend(found);
                    of.place_of(out, &["min_at", "max_at"]);
                }));
                Ok(json!(all.collect::<Vec<Value>>()).into())
            }))
        },
    },
    Tool {
        name: "samples",
        kind: Kind::Read,
        always: false,
        about: "The samples of series between two times: as they are where they are few, and else \
                the least, the most and the mean of each stretch. Look at a stretch again with \
                \"from\" and \"to\" to see it in detail.",
        input: || {
            Fields::none()
                .need("series", super::texts("Id of the series, as [\"1:12\"], or of up to 8 of them"))
                .may("from", number(FROM))
                .may("to", number(TO))
                .may("points", whole("So many rows at the most: 100, unless said otherwise, up to 2000"))
        },
        says: |app, input| {
            let of = all_called(app, &input.texts("series"));
            let time = |name: &str| input.number(name).ok().flatten().map(crate::text::number);
            match (time("from"), time("to")) {
                (Some(from), Some(to)) => {
                    tr!("ai-does-samples-from", of = of, from = from, to = to)
                },
                _ => tr!("ai-does-samples", of = of),
            }
        },
        run: |app, input| {
            let keys = all_series_of(app, input, "series")?;
            if keys.len() > 8 {
                return Err("Up to 8 series at a time".to_owned());
            }
            let of = keys.iter().map(|&key| Of::new(app, key)).collect::<Result<Vec<_>, _>>()?;
            let (from, to) = (input.number("from")?, input.number("to")?);
            let points = input.count("points", 100, 2000)?;
            Ok(job(app, move || {
                let mut all = of.iter().map(|of| of.told(|s, out| {
                    let which = s.within(from, to);
                    out.insert("samples".into(), json!(which.len()));
                    out.extend(rows(s, &which, points));
                }));
                Ok(match all.len() {
                    1 => all.next().unwrap_or_default(),
                    _ => json!(all.collect::<Vec<Value>>()),
                }.into())
            }))
        },
    },
    Tool {
        name: "values_at",
        kind: Kind::Read,
        always: false,
        about: "The values of series at some times, and where those times were: the position and how \
                far from the start of the recording. Give distances instead of times to ask what \
                was so many metres into the recording.",
        input: || {
            Fields::none()
                .need("series", super::texts("Ids of the series, as [\"1:12\"]"))
                .may("times", numbers("The times"))
                .may("distances", numbers("Or how far from the start, in metres"))
        },
        says: |app, input| {
            let of = all_called(app, &input.texts("series"));
            match input.numbers("times").unwrap_or_default().as_slice() {
                [] => tr!("ai-does-values-far", of = of),
                [t] => tr!("ai-does-values-at", of = of, t = t.to_string()),
                times => tr!("ai-does-values", of = of, n = times.len()),
            }
        },
        run: values_at,
    },
    Tool {
        name: LIST_SCRIPTS,
        kind: Kind::Read,
        always: false,
        about: "The scripts there are, with their settings. They make something of a series: \
                \"highlights\" mark the times and values worth looking at, \"timeseries\" make \
                another series, \"analysis\" a spectrum, a histogram or the like, \"kpi\" key \
                figures. With a \"kind\" it says what each setting does, too. Run one with \
                run_script.",
        input: || {
            let kinds = ScriptKind::ALL.map(ScriptKind::folder);
            Fields::none().may("kind", one_of("Only those of this kind", &kinds))
        },
        says: |_, input| match input.text("kind").and_then(|k| ScriptKind::of_folder(&k)) {
            Some(kind) => tr!("ai-does-scripts-for", kind = kind.title()),
            None => tr!("ai-does-scripts").to_owned(),
        },
        run: |app, input| {
            let kind = input.text("kind");
            app.want_scripts();
            Ok(Step::Later(Later::new(move |app| {
                let kind = kind.as_deref().and_then(ScriptKind::of_folder);
                scripts(app, kind).map(|found| found.map(Returned::from))
            })))
        },
    },
    Tool {
        name: "read_script",
        kind: Kind::Read,
        always: false,
        about: "The Python source of a script, to see what it does or to write one like it.",
        input: || Fields::none().need("script", text("Its key, as highlights/peaks")),
        says: |_, input| {
            tr!("ai-does-script", script = input.text("script").unwrap_or_default())
        },
        run: |app, input| {
            let key = input.need("script")?;
            let script = script_of(app, &key)?;
            let path = app.script_file(&script.key);
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{key}: {e}"))?;
            Ok(Step::Done(cut(text).into()))
        },
    },
    Tool {
        name: "read_result",
        kind: Kind::Read,
        always: false,
        about: "What a script made: the highlights with their times, values and places, and the \
                highest and lowest value of the series within each stretch of time; the key figures; \
                or the values of an analysis. run_script returns the same: this is for results that \
                were there before, and to see more of them.",
        input: || {
            Fields::none()
                .need("result", text("Id of the result, as 7:0"))
                .may("offset", whole("Leave out so many, for the next page"))
                .may("limit", whole("So many highlights or values at the most: 50, up to 1000"))
        },
        says: |app, input| {
            tr!("ai-does-found", of = called(app, &input.text("result").unwrap_or_default()))
        },
        run: |app, input| {
            let id = result_of(app, &input.need("result")?)?;
            let offset = input.count("offset", 0, usize::MAX)?;
            Ok(result(id, offset, input.count("limit", 50, 1000)?))
        },
    },
    Tool {
        name: LOOK,
        kind: Kind::Read,
        always: false,
        about: "A picture of what the user sees: the plots, the map, the page or the tables of the \
                tab that is open, or one plot. Use it to see the shape of something, or whether what \
                you made looks right. For numbers use samples and statistics: they are exact.",
        input: || Fields::none().may("plot", text("Only this one: its id, as p2, a1 or k1")),
        says: |_, input| match input.text("plot") {
            Some(_) => tr!("ai-does-see-plot").to_owned(),
            None => tr!("ai-does-see").to_owned(),
        },
        run: look,
    },
    Tool {
        name: "read_knowledge",
        kind: Kind::Read,
        always: false,
        about: "The knowledge base: what the user wrote down, or had you write down, about their \
                files, names, abbreviations and how they work. Without a file it lists those there \
                are. Read what may matter before you guess.",
        input: || {
            Fields::none()
                .may("file", text("Its name, as signals.md"))
                .may("all", flag("Read all of them"))
        },
        says: |_, input| match input.text("file") {
            Some(file) => tr!("ai-does-note-read", file = file),
            None => tr!("ai-does-note-look").to_owned(),
        },
        run: |app, input| {
            let folder = app.settings.ai.folder();
            if input.flag("all") == Some(true) {
                let all = store::knowledge(&folder).into_iter().map(|k| {
                    let text = store::read_knowledge(&folder, &k.name).unwrap_or_else(|e| e);
                    format!("## {}\n\n{text}", k.name)
                });
                let all = all.collect::<Vec<_>>().join("\n\n");
                return Ok(Step::Done(cut(all).into()));
            }
            match input.text("file") {
                Some(file) => store::read_knowledge(&folder, &file).map(|t| Step::Done(cut(t).into())),
                None => {
                    let all = store::knowledge(&folder).into_iter();
                    let all = all.map(|k| {
                        json!({"file": k.name, "about": k.about, "in_it": k.parts, "bytes": k.bytes})
                    });
                    Ok(json!({"files": all.collect::<Vec<_>>()}).into())
                }
            }
        },
    },
];

/// The tool that shows pictures, which not every model can be shown.
pub const LOOK: &str = "look";

fn look(app: &mut App, input: &Input) -> Result<Step, String> {
    if app.ai.model(&app.settings.ai).is_some_and(|m| m.images == Some(false)) {
        return Err("This model cannot be shown pictures. Use samples and statistics".to_owned());
    }
    let item = input.text("plot").map(|id| super::ui::plot_of(app, &id)).transpose()?;
    let what = match item {
        Some(_) => input.need("plot")?,
        None => format!("the tab {}", tab_name(app.tab)),
    };
    let (since, mut frames) = (Instant::now(), 0);
    let mut drawing: Option<Later> = None;
    Ok(Step::Later(Later::new(move |app| {
        if let Some(drawing) = &mut drawing {
            return (drawing.poll)(app);
        }
        // What was changed just now is laid out once it was drawn.
        frames += 1;
        if frames < 3 {
            return None;
        }
        match app.seen_by_ai(item) {
            Err(why) => return Some(Err(why)),
            Ok(None) if since.elapsed() < super::ui::PATIENCE => {}
            Ok(None) => return Some(Err("What is shown there is still being read".to_owned())),
            Ok(Some(draw)) => {
                let text = format!("What the user sees: {what}.");
                let made = super::job(app, move || Ok(Returned { text, pictures: vec![draw()?] }));
                if let Step::Later(later) = made {
                    drawing = Some(later);
                }
            }
        }
        None
    })))
}

// --- what is open ------------------------------------------------------------------------------

/// A unit as the user reads it, which is how it was written in the file. Scripts have it in UCUM, where
/// it was understood: `rpm` is `{rev}/min` there.
pub fn unit_seen(unit: &tsmodel::Unit) -> String {
    units::shown(unit.label())
}

/// A series in short.
pub fn brief(app: &App, key: SeriesKey) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), json!(id_of(key)));
    out.insert("name".into(), json!(plain_name(app, key)));
    if let Some(alias) = app.aliases.of(Named::Series(key)) {
        out.insert("alias".into(), json!(alias));
    }
    let unit = app.unit_of(key);
    if !unit_seen(&unit).is_empty() {
        out.insert("unit".into(), json!(unit_seen(&unit)));
    }
    let in_scripts = unit_text(&unit);
    if in_scripts != unit.label() {
        out.insert("unit_in_scripts".into(), json!(in_scripts));
    }
    if let Some(direction) = direction(&plain_name(app, key), &unit) {
        out.insert("direction".into(), json!(direction));
    }
    if let Some(shown) = shown_as(app, key) {
        out.insert("user_sees".into(), shown);
    }
    Value::Object(out)
}

/// What an acceleration is of, where its name only says X, Y or Z. Small models take any of them
/// for that along the car, whatever the instructions say.
fn direction(name: &str, unit: &tsmodel::Unit) -> Option<&'static str> {
    // A "g" can be grams too, but not beside such a name.
    let in_g = unit_text(unit) == "g" && name.to_lowercase().contains("acc");
    if !in_g && units::classify(unit) != Some(units::Measure::Acceleration) {
        return None;
    }
    // `AccZ_Front`, `acc z`, `aZ`, `ACCZ`
    let mut words = vec![String::new()];
    let mut before = ' ';
    for c in name.chars() {
        if !c.is_alphanumeric() || (before.is_lowercase() && c.is_uppercase()) {
            words.push(String::new());
        }
        if c.is_alphanumeric() {
            words.last_mut().expect("there is one").extend(c.to_lowercase());
        }
        before = c;
    }
    let mut axes = words.iter().filter_map(|word| {
        let rest = ["acceleration", "accel", "acc", "a"].iter().find_map(|w| word.strip_prefix(w));
        match rest.unwrap_or(word) {
            "x" => Some("along the vehicle, as X mostly is: speeding up and braking"),
            "y" => Some("across the vehicle, as Y mostly is: curves"),
            "z" => Some("up and down, as Z mostly is: bumps, and not braking"),
            _ => None,
        }
    });
    axes.next().filter(|_| axes.next().is_none())
}

/// What the user sees a value of a series as, where that is not what the tools tell: they have the
/// values of the file, as scripts do.
pub fn shown_as(app: &App, key: SeriesKey) -> Option<Value> {
    let (moved, to) = (app.transform(key), app.conversion(key));
    let times = moved.scale * to.as_ref().map_or(1.0, |to| to.factor);
    let plus = moved.offset * times;
    if to.is_none() && times == 1.0 && plus == 0.0 {
        return None;
    }
    let unit = to.map_or_else(|| unit_seen(&app.unit_of(key)), |to| units::shown(&to.label));
    let mut out = json!({"unit": unit, "value_times": value(times)});
    if plus != 0.0 {
        out["plus"] = value(plus);
    }
    Some(out)
}

fn plain_name(app: &App, key: SeriesKey) -> String {
    match app.result(key.file) {
        Some(d) => d.label(),
        None => app.info(key).map(|s| s.name.clone()).unwrap_or_default(),
    }
}

/// What tab this is, as the tools say it.
pub fn tab_name(tab: Tab) -> &'static str {
    match tab {
        Tab::TimeSeries => "time_series",
        Tab::Geospatial => "geospatial",
        Tab::Analysis => "analysis",
        Tab::Kpi => "kpis",
    }
}

/// So many of a kind are told unasked.
const FEW: usize = 40;

fn few(all: impl ExactSizeIterator<Item = Value>) -> Value {
    let more = all.len().saturating_sub(FEW);
    let mut all: Vec<Value> = all.take(FEW).collect();
    if more > 0 {
        all.push(json!(format!("… {more} more")));
    }
    json!(all)
}

/// What is open in the viewer.
/// Whether it is known where a file was at one of its times, or which channels likely say that:
/// what that is told as, and the channels.
fn place_told(app: &App, file: FileId, time: TimeBaseId) -> Option<(&'static str, String)> {
    let said = app.position(file, time).cloned();
    let how = if said.is_some() { "position" } else { "position_likely" };
    let channels = match said {
        Some(channels) => channels,
        None => Arc::new(app.likely_position(file, time)?),
    };
    Some((how, app.position_name(&PathKey { file, channels }).text().to_owned()))
}

/// The same of a file: of the first of its times there is something to say of.
fn place_of_file(app: &App, file: FileId, ds: &Dataset) -> Option<(&'static str, String)> {
    let mut times: Vec<TimeBaseId> = Vec::new();
    for s in ds.series.iter().filter(|s| !s.is_master) {
        if !times.contains(&s.time_base) {
            times.push(s.time_base);
        }
        if times.len() == 8 {
            break;
        }
    }
    let known = times.iter().find(|&&time| app.position(file, time).is_some());
    place_told(app, file, *known.or(times.first())?)
}

pub fn state(app: &App) -> Value {
    let mut out = Map::new();
    let mut put = |name: &str, v: Value| out.insert(name.to_owned(), v);
    put("tab", json!(tab_name(app.tab)));
    let files: Vec<Value> = app
        .files
        .iter()
        .map(|f| {
            let mut out = Map::new();
            out.insert("id".into(), json!(f.id.to_string()));
            out.insert("name".into(), json!(f.name()));
            if let Some(alias) = app.aliases.of(Named::File(f.id)) {
                out.insert("alias".into(), json!(alias));
            }
            match (&f.status, &f.dataset) {
                (Status::Failed(why), _) => _ = out.insert("failed".into(), json!(why)),
                (_, Some(ds)) => {
                    out.insert("format".into(), json!(ds.origin.format));
                    out.insert("series".into(), json!(ds.series.len()));
                    out.insert("groups".into(), json!(ds.groups.len()));
                    if let Some((how, channels)) = place_of_file(app, f.id, ds) {
                        out.insert(how.into(), json!(channels));
                    }
                    if let Some(ns) = ds.start_time_ns {
                        out.insert(
                            "recording_began".into(),
                            json!(tsmodel::meta::format_utc_ns(ns)),
                        );
                    }
                    if f.has_can && f.dbcs.is_empty() {
                        out.insert(
                            "note".into(),
                            json!("it has CAN frames, and no DBC to decode them"),
                        );
                    }
                }
                _ => _ = out.insert("state".into(), json!("is being opened")),
            }
            let offset = app.file_offsets(app.pane.align_starts).get(&f.id).copied().unwrap_or(0.0);
            if offset != 0.0 {
                // What a plot says is this much more than what the file does.
                out.insert("plotted_later_by".into(), json!(offset));
            }
            Value::Object(out)
        })
        .collect();
    put("files", few(files.into_iter()));
    match app.selection {
        Selection::None => {}
        Selection::File(file) => _ = put("selected", json!(id_of(MadeOf::File(file)))),
        Selection::Group(file, group) => {
            put("selected", json!(id_of(MadeOf::Group(file, group))));
        }
        Selection::Series(key) => _ = put("selected", brief(app, key)),
    }
    let plots: Vec<Value> = app
        .pane
        .model
        .items
        .iter()
        .map(|item| {
            let members = item.members.iter().map(|&key| brief(app, key));
            let mut out = Map::from_iter([
                ("plot".to_owned(), json!(plot_id(item.id))),
                ("series".to_owned(), few(members)),
            ]);
            if item.is_group() {
                out.insert("lines".into(), json!(mode_of(item.mode)));
            }
            if item.collapsed {
                out.insert("minimised".into(), json!(true));
            }
            Value::Object(out)
        })
        .collect();
    put("plots", few(plots.into_iter()));
    if let Some([from, to]) = app.pane.window() {
        put("time_window", json!([super::time(from), super::time(to)]));
    }
    if let Some([from, to]) = app.pane.extent {
        put("all_times_plotted", json!([super::time(from), super::time(to)]));
    }
    if !app.geo.on_map().is_empty() {
        put("on_the_map", few(app.geo.on_map().iter().map(|&key| brief(app, key))));
    }
    for (name, pages) in [("analysis_pages", &app.analysis.pages), ("kpi_pages", &app.kpi.pages)] {
        if pages.plotted().is_empty() {
            continue;
        }
        let open = pages.active().id;
        let all: Vec<Value> = pages
            .all
            .iter()
            .enumerate()
            .map(|(i, page)| {
                let plots = page.read().into_iter().map(|item| {
                    let results = item.members.iter().map(|&key| id_of(key));
                    let mut out =
                        json!({"plot": plot_id(item.id), "of": results.collect::<Vec<_>>()});
                    if item.is_group() && name == "analysis_pages" {
                        out["lines"] = json!(lines_of(item.arrangement));
                    }
                    out
                });
                json!({"page": i + 1, "name": page.name, "open": page.id == open,
                "plots": plots.collect::<Vec<_>>()})
            })
            .collect();
        put(name, json!(all));
    }
    if !app.post.results.is_empty() {
        put("results", few(app.post.results.iter().map(|d| of_result(app, d))));
    }
    Value::Object(out)
}

/// A result in short: what it is of, and what became of it.
pub fn of_result(app: &App, d: &Derived) -> Value {
    let mut out = Map::from_iter([
        ("id".to_owned(), json!(id_of(d.key()))),
        ("name".to_owned(), json!(d.label())),
        ("kind".to_owned(), json!(d.kind.folder())),
        ("script".to_owned(), json!(d.script)),
        ("of".to_owned(), json!(id_of(d.source))),
    ]);
    // A model that took a wrong id sees here what it was that of.
    if let MadeOf::Series(key) = d.source {
        out.extend(app.info(key).map(|s| ("of_name".to_owned(), json!(s.name))));
    }
    let seen = i18n::with(app.settings.locale.into(), || d.label());
    if seen != d.label() {
        out.insert("user_sees_name".into(), json!(seen));
    }
    if let Some(alias) = app.aliases.of(Named::Series(d.key())) {
        out.insert("alias".into(), json!(alias));
    }
    match d.range {
        Range::Whole => {}
        Range::Window => {
            out.insert("range".into(), json!("time_window: made again when other times are shown"));
        }
        Range::Times([from, to]) => {
            out.insert("range".into(), json!({"from": value(from), "to": value(to)}));
        }
    }
    let state = match (&d.failure, d.busy(), &d.handle) {
        (Some(failure), false, _) => format!("failed: {}", failure.text),
        (_, true, _) => "is being made".to_owned(),
        (_, _, None) => "is made once it is shown".to_owned(),
        _ => String::new(),
    };
    if !state.is_empty() {
        out.insert("state".into(), json!(state));
    }
    match d.kind {
        ScriptKind::Highlight => {
            out.insert("highlights".into(), json!(d.highlights().len()));
            if !d.shown {
                out.insert("hidden".into(), json!(true));
            }
        }
        ScriptKind::Kpi => {
            out.insert("kpis".into(), json!(d.kpis().map_or(0, |k| k.len())));
        }
        _ => {}
    }
    Value::Object(out)
}

// --- finding -----------------------------------------------------------------------------------

/// What a series is, in a list.
fn listed(app: &App, ds: &Dataset, key: SeriesKey) -> Value {
    let Value::Object(mut out) = brief(app, key) else { unreachable!("made as an object") };
    if let Some(s) = ds.series(key.series) {
        let groups = crate::app::groups_to(ds, s.group);
        if !groups.is_empty() {
            out.insert("group".into(), json!(groups.join(" / ")));
        }
        out.insert("samples".into(), json!(s.len));
        if s.is_master {
            out.insert("is_time".into(), json!(true));
        }
        if !s.dtype.is_plottable() {
            out.insert("no_numbers".into(), json!(s.dtype.to_string()));
        }
    }
    Value::Object(out)
}

fn find_series(app: &App, input: &Input) -> Result<Value, String> {
    let within = input.text("within").map(|id| source_of(app, &id)).transpose()?;
    let (offset, limit) = (input.count("offset", 0, usize::MAX)?, input.count("limit", 50, 500)?);
    let query = input.text("query").unwrap_or_default();
    let find = |query: &str| -> Vec<(FileId, SeriesKey)> {
        let pattern = Pattern::new(query, false);
        let mut found = Vec::new();
        for f in &app.files {
            let group = match within {
                Some(MadeOf::File(file)) if file == f.id => None,
                Some(MadeOf::Group(file, group)) if file == f.id => Some(group),
                Some(_) => continue,
                None => None,
            };
            let Some(ds) = &f.dataset else { continue };
            for s in &ds.series {
                let key = SeriesKey { file: f.id, series: s.id };
                let alias = app.aliases.of(Named::Series(key));
                let is = pattern.is_empty() || Name::found(&pattern, alias, &s.name, true);
                if is && group.is_none_or(|g| post::asked::is_in(ds, s, g)) {
                    found.push((f.id, key));
                }
            }
        }
        found
    };
    let mut note = None;
    let mut found = find(&query);
    if found.is_empty() && !query.is_empty() {
        // Those with one of the words, rather than nothing at all.
        let words = query.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 2);
        for word in words {
            let more: Vec<_> = find(word).into_iter().filter(|f| !found.contains(f)).collect();
            found.extend(more);
        }
        note = Some(match found.is_empty() {
            true => "Nothing is called that. List all series without a query, or ask the user.",
            false => "Nothing has all of that in its name. These have one of the words in theirs.",
        });
    }
    let all = found.len();
    let page = found
        .into_iter()
        .skip(offset)
        .take(limit)
        .filter_map(|(file, key)| Some(listed(app, app.dataset(file)?, key)));
    let page: Vec<Value> = page.collect();
    let mut out = json!({"found": all, "series": page});
    if let Some(note) = note {
        out["note"] = json!(note);
        // It may be what the user calls something else.
        let known = store::known_of(&app.settings.ai.folder(), &query);
        if !known.is_empty() {
            out["note"] = json!("Nothing is called that, but the knowledge base says what it is");
            out["knowledge"] = json!(known);
        }
    }
    if offset + page.len() < all {
        out["next_offset"] = json!(offset + page.len());
    }
    // What scripts made is looked for as well.
    let pattern = Pattern::new(&query, false);
    let results = app.post.results.iter().filter(|_| within.is_none() && offset == 0);
    let results = results.filter(|d| {
        let alias = app.aliases.of(Named::Series(d.key()));
        !pattern.is_empty() && Name::found(&pattern, alias, &d.name, true)
    });
    let results: Vec<Value> = results.map(|d| of_result(app, d)).collect();
    if !results.is_empty() {
        out["results"] = json!(results);
    }
    Ok(out)
}

// --- describing --------------------------------------------------------------------------------

fn meta(v: &MetaValue) -> Value {
    match v {
        MetaValue::Bool(v) => json!(v),
        MetaValue::Int(v) => json!(v),
        MetaValue::UInt(v) => json!(v),
        MetaValue::Float(v) => value(*v),
        MetaValue::Text(v) => json!(v.chars().take(2000).collect::<String>()),
        MetaValue::Bytes(_) => json!(v.to_string()),
        MetaValue::List(items) => items.iter().take(100).map(meta).collect(),
        MetaValue::Map(map) => metadata(map),
    }
}

fn metadata(m: &Metadata) -> Value {
    Value::Object(m.iter().map(|(k, v)| (k.clone(), meta(v))).collect())
}

fn describe(app: &mut App, input: &Input) -> Result<Step, String> {
    let of = source_of(app, &input.need("id")?)?;
    let file = of.file();
    if let (MadeOf::Series(key), Some(d)) = (of, app.result(file)) {
        let mut out = of_result(app, d);
        out["unit"] = json!(unit_seen(&app.unit_of(key)));
        out["settings"] = json!(d.settings);
        if app.is_by_ai(file) {
            out["by_an_ai"] = json!(true);
        }
        if let Some(root) = app.root_series(key) {
            out["of_the_series"] = brief(app, root);
        }
        return Ok(out.into());
    }
    let ds = app.dataset(file).cloned().ok_or("The file is still being opened")?;
    let handle = app.handle_of(file).ok_or("The file is still being opened")?;
    match of {
        MadeOf::File(_) => {
            let f = app.file(file).ok_or("The file is not open")?;
            let groups = ds.groups.iter().take(200).map(|g| {
                let members = ds.series.iter().filter(|s| s.group == Some(g.id)).count();
                json!({
                    "id": id_of(MadeOf::Group(file, g.id)),
                    "name": crate::app::groups_to(&ds, Some(g.id)).join(" / "),
                    "series": members,
                    "comment": g.comment.as_deref().unwrap_or_default(),
                })
            });
            let times = ds.time_bases.iter().take(100).map(|t| {
                json!({"name": t.name, "samples": t.len, "unit": unit_text(&t.unit),
                    "how_sure": format!("{:?}", t.confidence)})
            });
            Ok(json!({
                "id": id_of(of),
                "name": f.name(),
                "path": f.path.display().to_string(),
                "format": ds.origin.format,
                "recording_began": ds.start_time_ns.map(tsmodel::meta::format_utc_ns),
                "series": ds.series.len(),
                "groups": groups.collect::<Vec<_>>(),
                "groups_there_are": ds.groups.len(),
                "times": times.collect::<Vec<_>>(),
                "metadata": metadata(&ds.metadata),
                "warnings": ds.warnings.iter().take(20).collect::<Vec<_>>(),
                "decoded_with": f.dbcs.iter().map(|d| d.name.clone()).collect::<Vec<_>>(),
            })
            .into())
        }
        MadeOf::Group(_, group) => {
            let g = ds.group(group).ok_or("There is no such group")?.clone();
            let members = ds.series.iter().filter(|s| s.group == Some(group)).count();
            let within = ds.groups.iter().filter(|other| other.parent == Some(group));
            let within =
                within.map(|g| json!({"id": id_of(MadeOf::Group(file, g.id)), "name": g.name}));
            let mut out = json!({
                "id": id_of(of),
                "name": crate::app::groups_to(&ds, Some(group)).join(" / "),
                "comment": g.comment.as_deref().unwrap_or_default(),
                "series": members,
                "groups_in_it": within.collect::<Vec<_>>(),
            });
            Ok(job(app, move || {
                let mut all = g.metadata.clone();
                all.extend(handle.metadata(Item::Group(group)).ok().flatten().unwrap_or_default());
                out["metadata"] = metadata(&all);
                Ok(cut(out.to_string()).into())
            }))
        }
        MadeOf::Series(key) => {
            let s = ds.series(key.series).ok_or("There is no such series")?.clone();
            let mut out = listed(app, &ds, key);
            out["type"] = json!(s.dtype.to_string());
            if let Some(comment) = &s.comment {
                out["comment"] = json!(comment);
            }
            if let Some(how) = &s.conversion {
                out["made_from_raw_by"] = json!(how);
            }
            if let Some(table) = &s.value_table {
                out["values_stand_for"] = texts(table);
            }
            if let Some(t) = ds.time_base(s.time_base) {
                let what = match t.quantity {
                    Quantity::Time => "time",
                    Quantity::Angle => "angle",
                    Quantity::Distance => "distance",
                    Quantity::Index => "number of the sample, as the file has no time for it",
                    Quantity::Other => "other",
                };
                out["over"] = json!({"what": what, "unit": unit_seen(&t.unit), "name": t.name,
                    "how_sure": format!("{:?}", t.confidence), "note": t.note});
            }
            let moved = app.transform(key);
            if !moved.is_identity() {
                out["shown_moved"] =
                    json!({"shift": moved.shift, "offset": moved.offset, "scale": moved.scale});
            }
            let place = app.time_of(key).and_then(|(file, time)| place_told(app, file, time));
            if let Some((how, channels)) = place {
                out[how] = json!(channels);
            }
            let made =
                app.post.results.iter().filter(|d| d.source == of).map(|d| of_result(app, d));
            let made: Vec<Value> = made.collect();
            if !made.is_empty() {
                out["results"] = json!(made);
            }
            Ok(job(app, move || {
                let mut all = s.metadata.clone();
                all.extend(handle.metadata(Item::Series(s.id)).ok().flatten().unwrap_or_default());
                if !all.is_empty() {
                    out["metadata"] = metadata(&all);
                }
                Ok(cut(out.to_string()).into())
            }))
        }
    }
}

// --- samples -----------------------------------------------------------------------------------

/// A series, for another thread to read.
struct Of {
    handle: std::sync::Arc<tsmodel::DatasetHandle>,
    key: SeriesKey,
    brief: Value,
    place: Option<Where>,
}

impl Of {
    fn new(app: &App, key: SeriesKey) -> Result<Of, String> {
        let handle = app.handle_of(key.file);
        let handle =
            handle.ok_or_else(|| match app.result(key.file).and_then(|d| d.failure.as_ref()) {
                Some(failure) => format!("{} was not made: {}", id_of(key), failure.text),
                None => format!("{} is not there yet", id_of(key)),
            })?;
        Ok(Of { handle, key, brief: brief(app, key), place: app.whereabouts(key) })
    }

    /// What it is, and what `more` finds of its samples.
    fn told(&self, more: impl FnOnce(&Samples, &mut Map<String, Value>)) -> Value {
        let Value::Object(mut out) = self.brief.clone() else { unreachable!("made as an object") };
        match Samples::read(&self.handle, self.key.series) {
            Ok(samples) => more(&samples, &mut out),
            Err(e) => _ = out.insert("failed".into(), json!(e)),
        }
        Value::Object(out)
    }

    /// Say where it was at the times that some fields of `out` are.
    fn place_of(&self, out: &mut Map<String, Value>, at: &[&str]) {
        let Some(places) = self.place.as_ref().and_then(|at| Places::of(at).ok()) else { return };
        for name in at {
            if let Some(t) = out.get(*name).and_then(Value::as_f64) {
                out.insert(format!("{name}_place"), places.at(t));
            }
        }
    }
}

fn values_at(app: &mut App, input: &Input) -> Result<Step, String> {
    let keys = all_series_of(app, input, "series")?;
    let of = keys.iter().take(50).map(|&key| Of::new(app, key)).collect::<Result<Vec<_>, _>>()?;
    let (times, far) = (input.numbers("times")?, input.numbers("distances")?);
    if times.is_empty() && far.is_empty() {
        return Err("Give \"times\" or \"distances\"".to_owned());
    }
    Ok(job(app, move || {
        let places = of[0].place.as_ref().map(Places::of);
        let mut times = times;
        if !far.is_empty() {
            let places = match &places {
                Some(Ok(places)) => places,
                Some(Err(why)) => return Err(format!("Its position cannot be read: {why}")),
                None => return Err(NO_POSITION.to_owned()),
            };
            times.extend(far.iter().map(|&d| places.time_at(d)));
        }
        let samples: Vec<_> =
            of.iter().map(|of| Samples::read(&of.handle, of.key.series)).collect();
        let rows = times.iter().take(500).map(|&t| {
            let mut out = Map::from_iter([("time".to_owned(), super::time(t))]);
            for (of, samples) in of.iter().zip(&samples) {
                let found = match samples {
                    Ok(s) => s.nearest(t).map_or(Value::Null, |i| value(s.y[i])),
                    Err(e) => json!(e),
                };
                out.insert(id_of(of.key), found);
            }
            if let Some(Ok(places)) = &places {
                out.insert("place".into(), places.at(t));
            }
            Value::Object(out)
        });
        let rows: Vec<Value> = rows.collect();
        let series: Vec<Value> = of.iter().map(|of| of.brief.clone()).collect();
        Ok(json!({"series": series, "at": rows}).into())
    }))
}

const NO_POSITION: &str =
    "Nobody said where this was recorded: the user can set the channels of its \
                           position on the map of the Geospatial tab, or in the Info panel";

// --- scripts -----------------------------------------------------------------------------------

/// The scripts there are, once they are read. What each setting does is told only of those of a
/// kind: of all of them it is more than anybody wants to read.
fn scripts(app: &App, kind: Option<ScriptKind>) -> Option<Result<Value, String>> {
    match &app.post.registry {
        Registry::Loading => None,
        Registry::Failed(why) => Some(Err(format!("The scripts cannot be read: {}", why.text))),
        Registry::Unknown | Registry::Loaded(_) => {
            let all = app.post.scripts().iter().filter(|s| kind.is_none_or(|kind| s.kind == kind));
            let all: Vec<Value> = all.map(|s| script_told(app, s, kind.is_some())).collect();
            let mut out = json!({"scripts": all});
            if all.is_empty() {
                out["note"] = json!("There are none of these: write one with write_script");
            } else if kind.is_none() {
                out["note"] = json!("With a \"kind\" this says what the settings do, too");
            }
            Some(Ok(out))
        }
    }
}

/// So many scripts of the user's own are named in the prompt at the most.
const NAMED: usize = 60;

/// The scripts in short, for the prompt: what each is for, and what can be set of it.
pub fn scripts_in_short(app: &App) -> String {
    match &app.post.registry {
        Registry::Failed(why) => return format!("None can be used: {}", why.text),
        Registry::Loaded(_) => {}
        Registry::Loading | Registry::Unknown => {
            return "They are being read: list_scripts has them.".to_owned()
        }
    }
    let usable = |s: &&Script| s.error.is_none() && !s.is_draft();
    let all: Vec<&Script> = app.post.scripts().iter().filter(usable).collect();
    let (standard, own): (Vec<&Script>, Vec<&Script>) = all.iter().partition(|s| s.is_standard());
    let line = |s: &&Script| {
        let settings = s.settings.iter().map(|setting| match &setting.kind {
            post::Kind::Choice(all) => {
                let all: Vec<&str> = all.iter().map(Spoken::original).collect();
                format!("{} ({})", setting.name, all.join(" | "))
            }
            _ => setting.name.clone(),
        });
        let settings: Vec<String> = settings.collect();
        let settings = match settings.is_empty() {
            true => String::new(),
            false => format!(" Settings: {}.", settings.join(", ")),
        };
        let about = s.description.split_whitespace().collect::<Vec<_>>().join(" ");
        let on = match s.input {
            post::Input::Series => String::new(),
            other => format!(" Runs on {}.", runs_on(other)),
        };
        format!("- {}: {about}{on}{settings}", s.key)
    };
    let mut out: Vec<String> = standard.iter().map(line).collect();
    if !own.is_empty() {
        out.push("\nAnd these are the user's own:\n".to_owned());
        out.extend(own.iter().take(NAMED).map(line));
    }
    if own.len() > NAMED {
        out.push(format!("- and {} more, which list_scripts has", own.len() - NAMED));
    }
    match out.is_empty() {
        true => "There are none yet.".to_owned(),
        false => out.join("\n"),
    }
}

/// What the model is told that wants to write a script of a kind without having looked which there
/// are; None if there are none.
pub fn look_first(app: &App, kind: ScriptKind) -> Option<String> {
    let there = app.post.scripts().iter().filter(|s| s.kind == kind && !s.is_draft());
    let there: Vec<Value> = there.map(|s| script_told(app, s, true)).collect();
    if there.is_empty() {
        return None;
    }
    Some(format!(
        "{LOOK_FIRST} whether one of these does it. Another label, another place for it, a limit, a \
         least duration, a unit or a stretch of time is a setting for run_script and no new script; \
         and one can go on with what another made. If none does it, or the user asked you to \
         write a script, call write_script again as you did: it is not sent back twice.\n{}",
        json!({"scripts": there})
    ))
}

/// How [`look_first`] begins.
pub const LOOK_FIRST: &str = "Nothing is written yet. Look first";

/// What a script takes, in words.
pub fn runs_on(input: post::Input) -> &'static str {
    match input {
        post::Input::Series => "a series",
        post::Input::Analysis => "what an analysis made",
        post::Input::Any => "a series, or what an analysis made",
        post::Input::Group => "a group",
        post::Input::File => "a file",
        post::Input::GroupOrFile => "a group or a file",
        post::Input::AnyOfFile => "a series, a group or a file",
    }
}

/// What a script is, and what can be set of it: `explained`, with what each setting does.
pub fn script_told(app: &App, s: &Script, explained: bool) -> Value {
    let mut out = Map::from_iter([
        ("script".to_owned(), json!(s.key)),
        ("name".to_owned(), json!(s.title.as_str())),
    ]);
    let seen = i18n::with(app.settings.locale.into(), || s.title.to_string());
    if seen != s.title.as_str() {
        out.insert("user_sees_name".into(), json!(seen));
    }
    if !s.description.is_empty() {
        // What a setting is in, such as a share of the range, stands further down.
        let notes: String = s.notes.chars().take(600).collect();
        out.insert("about".into(), json!(format!("{} {notes}", s.description).trim()));
    }
    out.insert("runs_on".into(), json!(runs_on(s.input)));
    if s.holds != [post::ValueKind::Numbers] {
        let of: Vec<&str> = s.holds.iter().map(|of| of.name()).collect();
        out.insert("takes_values_of".into(), json!(of));
    }
    let settings = s.settings.iter().map(|setting| {
        let mut out = Map::from_iter([
            ("name".to_owned(), json!(setting.name)),
            ("usual".to_owned(), setting.default.clone()),
        ]);
        match &setting.kind {
            post::Kind::Choice(all) => {
                let all: Vec<&str> = all.iter().map(Spoken::original).collect();
                out.insert("one_of".into(), json!(all));
            }
            post::Kind::Channel(find) => {
                out.insert("is".into(), json!("the id of a series of the same file"));
                out.insert("found_by".into(), json!(find));
            }
            post::Kind::Channels => {
                let is = "a list of ids of series of the same file, or of {\"id\", \"alias\"}";
                out.insert("is".into(), json!(is));
            }
            kind => _ = out.insert("is".into(), json!(format!("{kind:?}").to_lowercase())),
        }
        if explained && !setting.description.is_empty() {
            out.insert("does".into(), json!(setting.description.as_str()));
        }
        Value::Object(out)
    });
    let settings: Vec<Value> = settings.collect();
    if !settings.is_empty() {
        out.insert("settings".into(), json!(settings));
    }
    if let Some(error) = &s.error {
        out.insert("cannot_be_used".into(), json!(error.text));
    }
    if s.is_draft() {
        out.insert("draft".into(), json!("written by an AI, and not saved by the user yet"));
    }
    Value::Object(out)
}

/// A script by its key, or by its name; or by its kind and what its file is called, without the
/// folders between them. Of several it is the one that comes with the viewer.
pub fn script_of<'a>(app: &'a App, key: &str) -> Result<&'a Script, String> {
    let key = key.trim().trim_end_matches(".py");
    // A draft that the user saved goes on under the name that it has now.
    let key = app.ai.saved.get(key).map_or(key, String::as_str);
    let all = app.post.scripts();
    if let Some(exact) = all.iter().find(|s| s.key == key) {
        return Ok(exact);
    }
    let file = |s: &Script| s.key.rsplit('/').next().unwrap_or_default().to_owned();
    let (kind, name) = match (key.split_once('/'), key.rsplit('/').next()) {
        (Some((kind, _)), Some(name)) => (ScriptKind::of_folder(kind), name),
        _ => (None, key),
    };
    let is = |s: &&Script| match key.contains('/') {
        true => kind == Some(s.kind) && !s.is_draft() && file(s).eq_ignore_ascii_case(name),
        false => s.name.eq_ignore_ascii_case(key) || file(s).eq_ignore_ascii_case(key),
    };
    let named: Vec<&Script> = all.iter().filter(is).collect();
    let standard: Vec<&Script> = named.iter().copied().filter(|s| s.is_standard()).collect();
    match (&named[..], &standard[..]) {
        ([one], _) | (_, [one]) => Ok(one),
        ([], _) => Err(format!("There is no script {key}: list_scripts has those there are")),
        (some, _) => {
            let some: Vec<&str> = some.iter().map(|s| s.key.as_str()).collect();
            Err(format!("{key} can be {}: say which", some.join(" or ")))
        }
    }
}

// --- results -----------------------------------------------------------------------------------

/// What a result is, once it is made.
pub fn result(id: FileId, offset: usize, limit: usize) -> Step {
    let mut reading: Option<Later> = None;
    Step::Later(
        Later::new(move |app| {
            if let Some(reading) = &mut reading {
                return (reading.poll)(app);
            }
            let Some(d) = app.result(id) else {
                return Some(Err("The user removed it before it was made".to_owned()));
            };
            if d.busy() {
                return None;
            }
            if let Some(failure) = &d.failure {
                let detail = match failure.detail.trim() {
                    "" => String::new(),
                    detail => format!("\n{detail}"),
                };
                return Some(Err(format!("The script failed: {}{detail}", failure.text)));
            }
            match told(app, id, offset, limit) {
                Step::Done(done) => Some(Ok(done)),
                Step::Later(mut later) => {
                    let now = (later.poll)(app);
                    reading = Some(later);
                    now
                }
            }
        })
        .or_stop(App::stop_scripts),
    )
}

fn told(app: &App, id: FileId, offset: usize, limit: usize) -> Step {
    let Some(d) = app.result(id) else { return json!({}).into() };
    let mut out = of_result(app, d);
    let key = d.key();
    match d.kind {
        ScriptKind::Highlight => {
            let all: Vec<_> = d.highlights().to_vec();
            // The series it was run on, which is one that a script made where it was run on that.
            let (place, of) = (app.whereabouts(key), d.source.series());
            // What is over a frequency, say, was nowhere.
            let over_time =
                app.result(d.source.file()).is_none_or(|s| s.kind == ScriptKind::TimeSeries);
            let place = place.filter(|_| over_time);
            if let Some(of) = of {
                out["unit"] = json!(unit_seen(&app.unit_of(of)));
                if let Some(shown) = shown_as(app, of) {
                    out["user_sees"] = shown;
                }
            }
            if let Some((how, _)) = app
                .time_of(key)
                .filter(|_| over_time && app.tab != Tab::Geospatial)
                .and_then(|(file, time)| place_told(app, file, time))
            {
                out["next"] = json!(match how {
                    "position" =>
                        "These can be seen on the map as well. If the user asked where something \
                         is, call show_on_map now, and do not only offer it",
                    _ =>
                        "The file has channels that look like a position. If the user asked where \
                         something is, do not only offer the map: call show_on_map now, which takes \
                         them, and then read_result, which tells where each was",
                });
            }
            if all.is_empty() {
                out["next"] = json!(
                    "Nothing was found with these settings. What they mean is in \"about\" of \
                     list_scripts, or in the script: read_script. Try others with change_result \
                     on this one, so that no empty result is left"
                );
            }
            let of = of.filter(|_| over_time).and_then(|of| Some((app.handle_of(of.file)?, of)));
            job(app, move || {
                let places = place.as_ref().and_then(|at| Places::of(at).ok());
                let some: Vec<_> = all.iter().skip(offset).take(limit).collect();
                let stretch = |h: &&post::made::Highlight| match h.x {
                    Some(Span::From(from, to)) => (from, to),
                    // Of a moment there is no more to say than its value.
                    _ => (f64::NAN, f64::NAN),
                };
                let stretches: Vec<_> = some.iter().map(stretch).collect();
                let samples = of
                    .filter(|_| stretches.iter().any(|s| s.0.is_finite()))
                    .and_then(|(handle, of)| Samples::read(&handle, of.series).ok());
                let ends = samples.as_ref().map(|s| s.ends_of(&stretches)).unwrap_or_default();
                let span = |span: Span| match span {
                    Span::At(v) => super::time(v),
                    Span::From(a, b) => json!([super::time(a), super::time(b)]),
                };
                let one = |(n, h): (usize, &&post::made::Highlight)| {
                    let mut out = Map::new();
                    for (name, v) in [("at", h.x), ("value", h.y)] {
                        if let Some(v) = v {
                            out.insert(name.into(), span(v));
                        }
                    }
                    for (name, text) in [("label", &h.label), ("note", &h.note)] {
                        if !text.is_empty() {
                            out.insert(name.into(), json!(text.as_str()));
                        }
                    }
                    if let Some(colour) = h.colour {
                        out.insert("color".into(), json!(colour.said()));
                    }
                    if let (Some(places), Some(x)) = (&places, h.x) {
                        let place = match x {
                            Span::At(t) => places.at(t),
                            Span::From(a, b) => json!({"from": places.at(a), "to": places.at(b)}),
                        };
                        out.insert("place".into(), place);
                    }
                    if let (Some(s), Some(&Some((least, most)))) = (&samples, ends.get(n)) {
                        // Of one sample there is only one value.
                        let least = (least != most).then_some(("lowest", least));
                        for (name, i) in [("highest", most)].into_iter().chain(least) {
                            let mut end =
                                json!({"at": super::time(s.x(i)), "value": value(s.y[i])});
                            if let Some(places) = &places {
                                end["place"] = places.at(s.x(i));
                            }
                            out.insert(name.into(), end);
                        }
                    }
                    Value::Object(out)
                };
                let some: Vec<Value> = some.iter().enumerate().map(one).collect();
                if offset + some.len() < all.len() {
                    out["next_offset"] = json!(offset + some.len());
                }
                out["found"] = json!(some);
                Ok(cut(out.to_string()).into())
            })
        }
        ScriptKind::Kpi => {
            let all = d.kpis().into_iter().flat_map(|all| all.iter()).skip(offset).take(limit);
            let one = |k: &post::made::Kpi| {
                json!([k.name.as_str(), k.value.map_or(Value::Null, value), unit_seen(&k.unit)])
            };
            out["columns"] = json!(["name", "value", "unit"]);
            out["rows"] = all.map(one).collect();
            Step::Done(cut(out.to_string()).into())
        }
        ScriptKind::Analysis => {
            let (Some(analysis), Some(handle)) = (d.analysis().cloned(), d.handle.clone()) else {
                return out.into();
            };
            // Named as they are in the plot: what is over a speed is not over time.
            let with_unit = |name: &str, unit: &tsmodel::Unit| match unit_seen(unit) {
                unit if unit.is_empty() => name.to_owned(),
                unit => format!("{name} [{unit}]"),
            };
            let over = {
                let ds = handle.dataset();
                let base = ds.series(key.series).and_then(|s| ds.time_base(s.time_base));
                base.map_or_else(String::new, |base| with_unit(&analysis.x_label, &base.unit))
            };
            let values = with_unit(&analysis.label, &app.unit_of(key));
            job(app, move || {
                let s = Samples::read(&handle, key.series)?;
                out["values_are"] = json!(values);
                out["over"] = json!(over);
                match &analysis.shape {
                    Shape::Line | Shape::Points | Shape::Bins { .. } => {
                        let which = s.within(None, None);
                        out["figures"] = match &analysis.shape {
                            Shape::Bins { edges } => bins_told(&s, edges),
                            _ => line_told(statistics(&s, &which)),
                        };
                        let some: Vec<usize> = which.into_iter().skip(offset).collect();
                        for (name, v) in rows(&s, &some, limit) {
                            out[name] = v;
                        }
                        out["columns"] = match out["columns"].as_array().map(Vec::len) {
                            Some(2) => json!([over, values]),
                            _ => json!([
                                format!("{over} from"),
                                format!("{over} to"),
                                format!("least {values}"),
                                format!("most {values}"),
                                format!("mean {values}"),
                            ]),
                        };
                    }
                    Shape::Grid { x, y, y_label, y_unit } => {
                        out["and_over"] = json!(format!("{y_label} [{}]", unit_seen(y_unit)));
                        let mut best: Vec<usize> =
                            (0..s.y.len()).filter(|&i| s.y[i].is_finite()).collect();
                        best.sort_unstable_by(|&a, &b| s.y[b].total_cmp(&s.y[a]));
                        let row = |&i: &usize| {
                            let (row, column) = (i / x.len().max(1), i % x.len().max(1));
                            let at = |v: &[f64], i: usize| {
                                v.get(i).copied().map_or(Value::Null, super::time)
                            };
                            json!([at(x, column), at(y, row), value(s.y[i])])
                        };
                        out["grid"] = json!([x.len(), y.len()]);
                        out["columns"] =
                            json!([over, out["and_over"], format!("{values}, the largest first")]);
                        out["rows"] = best.iter().skip(offset).take(limit).map(row).collect();
                    }
                }
                Ok(cut(out.to_string()).into())
            })
        }
        ScriptKind::TimeSeries => {
            let Ok(of) = Of::new(app, key) else { return out.into() };
            job(app, move || {
                out["figures"] = of.told(|s, all| {
                    let which = s.within(None, None);
                    let Value::Object(found) = statistics(s, &which) else { return };
                    all.extend(found);
                });
                Ok(cut(out.to_string()).into())
            })
        }
    }
}

/// The key figures of a line over something that is no time, with names that say which are along that.
fn line_told(figures: Value) -> Value {
    let Value::Object(all) = figures else { return figures };
    let named = all.into_iter().filter_map(|(name, v)| {
        let name = match name.as_str() {
            "samples" => "points",
            "from" => "x_from",
            "to" => "x_to",
            "min_at" => "min_at_x",
            "max_at" => "max_at_x",
            "sampled_every" => "x_step",
            // Points further apart are no gap, as in a spectrum by octaves.
            "gaps_longer_than_5_samples" => return None,
            other => other,
        };
        Some((name.to_owned(), v))
    });
    Value::Object(named.collect())
}

/// What there is to say of a histogram: how its counts are spread among each other says nothing.
fn bins_told(s: &Samples, edges: &[f64]) -> Value {
    let known = || (0..s.y.len()).filter(|&i| s.y[i].is_finite());
    let most = known().rev().max_by(|&a, &b| s.y[a].total_cmp(&s.y[b]));
    let mut out = json!({"bins": s.y.len(), "all_of_them": value(known().map(|i| s.y[i]).sum())});
    if let (Some(&from), Some(&to)) = (edges.first(), edges.last()) {
        (out["from"], out["to"]) = (super::time(from), super::time(to));
    }
    if let Some((most, [from, to])) =
        most.and_then(|i| Some((i, [edges.get(i)?, edges.get(i + 1)?])))
    {
        out["fullest_bin"] = json!({"from": super::time(*from), "to": super::time(*to),
            "has": value(s.y[most])});
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_acceleration_says_which_way_it_is_by_its_name() {
        let of = |name: &str, unit: &str| {
            let said = direction(name, &tsmodel::Unit::from_raw(unit))?;
            said.split(' ').next()
        };
        for name in ["AccZ_Front", "acc z", "aZ", "ACCZ", "z", "Accel_Z", "body.acc.z"] {
            assert_eq!(of(name, "m/s2"), Some("up"), "{name}");
        }
        assert_eq!((of("AccX", "g"), of("ay", "m/s2")), (Some("along"), Some("across")));
        for name in ["Acc_Front", "Lat_Acceleration", "AccXYZ", "acc_x_z", "Axle", "Jazz", ""] {
            assert_eq!(of(name, "m/s2"), None, "{name}");
        }
        assert_eq!((of("PosZ", "m"), of("Z", "g")), (None, None));
    }
}
