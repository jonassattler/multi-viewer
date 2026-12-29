//! The tools that work the viewer. What they do is what a person does with a click, by the same
//! [`Action`]s, and they say what came of it only once it is there.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use tsmodel::{SeriesId, TimeBaseId, Unit};

use super::read::{self, script_of};
use super::{
    all_called, all_series_of, and_on_the_map, called, cut, flag, id_of, number, one_of, result_of,
    series_of, source_of, text, texts, whole, Fields, Input, Kind, Later, Returned, Step, Tool,
};
use crate::analysis::layout::{Holds, PageId, Pages, Place, Side};
use crate::analysis::Act;
use crate::app::{Action, App, LineColour, Selection, SeriesData, Transform};
use crate::colourmap::{ColourMap, Scheme};
use crate::figure::Pin;
use crate::files::{DbcSource, FileId, SeriesKey, Status};
use crate::geo::{self, Channels, PathKey, PathState};
use crate::i18n::{self, Spoken};
use crate::kpi::table::{self, By, Reference, Shown, Sorted};
use crate::layout::{Arrangement, Dragged, GroupMode, ItemId, Target};
use crate::names::Named;
use crate::post::{self, chosen, Changed, MadeOf, Order, Range, Registry, Script, ScriptKind};
use crate::style::{Interp, Marks};
use crate::tab::Tab;
use crate::tr;
use crate::units::{self, UnitConvert, UnitPick};

const TABS: [&str; 4] = ["time_series", "geospatial", "analysis", "kpis"];
const RANGES: [&str; 2] = ["whole", "time_window"];
const RANGE: &str =
    "For analysis and kpi: of the whole series, or of the times that are seen, and \
                     then it is made again whenever the user looks at others";
/// What "on_map" is, wherever something is marked.
pub const ON_MAP: &str =
    "Show it on the map too, and return where each was. Say true whenever the \
                          user asks where something is, and the file says \"position\" or \
                          \"position_likely\"";
const FROM: &str =
    "For analysis and kpi: only of the time from here on, in that of the series. It \
                    stays so whatever is seen: use it to compare two stretches";
const PLOT: &str = "Id of a plot, a group or a table, as p2, a1 or k1; or of a series in it";

/// How the plots of a group are to one another, as the tools say it.
const LINES: [(&str, Arrangement); 8] = [
    ("stacked", Arrangement::Stacked),
    ("same_axis", Arrangement::Together),
    ("own_axes", Arrangement::TogetherOwnY),
    ("stacked_own_x", Arrangement::StackedOwnX),
    ("beside", Arrangement::Beside),
    ("beside_same_x", Arrangement::BesideCommonX),
    ("own_x", Arrangement::TogetherOwnX),
    ("own_x_and_y", Arrangement::TogetherOwnXY),
];

/// What those over time have of these.
const MODES: [(&str, GroupMode); 3] = [
    ("stacked", GroupMode::Separate),
    ("same_axis", GroupMode::Same),
    ("own_axes", GroupMode::Shared),
];

pub static TOOLS: &[Tool] = &[
    Tool {
        name: "show_tab",
        kind: Kind::Ui,
        always: false,
        about: "Opens a tab of the viewer. The tools that plot, map or run something open the right \
                one by themselves.",
        input: || Fields::none().need("tab", one_of("Which", &TABS)),
        says: |_, input| {
            let tab = input.text("tab").and_then(|t| tab_of(&t).ok());
            tr!("ai-does-tab", tab = tab.map_or("…", Tab::label))
        },
        run: |app, input| {
            app.apply(Action::ShowTab(tab_of(&input.need("tab")?)?));
            Ok(json!({"tab": read::tab_name(app.tab)}).into())
        },
    },
    Tool {
        name: "plot",
        kind: Kind::Ui,
        always: false,
        about: "Plots series and what scripts made. What is over time goes to the plots of the time \
                series, and what an analysis made to the open page of the analysis tab. Each gets a \
                plot of its own, or all of them become one group with \"together\". Highlights are \
                shown with the plot of their series: run_script plots that by itself.",
        input: || {
            Fields::none()
                .need("series", texts("Ids of series, as [\"1:12\", \"7:0\"]"))
                .may("together", one_of(
                    "Make one group of them: stacked has a band for each, same_axis all lines in one \
                     window with one y axis (for the same unit), own_axes a y axis for each line",
                    &["stacked", "same_axis", "own_axes"],
                ))
        },
        says: |app, input| {
            let what = all_called(app, &input.texts("series"));
            match input.text("together") {
                Some(_) => tr!("ai-does-plot-together", of = what),
                None => tr!("ai-does-plot", of = what),
            }
        },
        run: plot,
    },
    Tool {
        name: "unplot",
        kind: Kind::Ui,
        always: false,
        about: "Takes plots away. The series stay in their files, and what scripts made stays too.",
        input: || {
            Fields::none()
                .may("series", texts("Ids of the series to take away"))
                .may("plots", texts("Ids of whole plots or groups, as p2 or a1"))
                .may("all", flag("Every plot over time"))
        },
        says: |app, input| match input.flag("all") {
            Some(true) => tr!("ai-does-unplot-all").to_owned(),
            _ if input.get("series").is_none() => {
                tr!("ai-does-unplot-plots", plots = input.texts("plots").join(", "))
            }
            _ => tr!("ai-does-unplot", of = all_called(app, &input.texts("series"))),
        },
        run: unplot,
    },
    Tool {
        name: "arrange_plot",
        kind: Kind::Ui,
        always: false,
        about: "Changes how a plot, a group of plots or a table is arranged: how the lines of a group \
                are drawn, what it is joined with, where it is. Give only what is to change.",
        input: || {
            Fields::none()
                .need("plot", text(PLOT))
                .may("lines", one_of(
                    "How those of a group are drawn. Over time there are only the first three",
                    &LINES.map(|(name, _)| name),
                ))
                .may("join", text("Put it into the group or the table with this id"))
                .may("take_out", text("Id of a series in it that gets a plot of its own"))
                .may("ungroup", flag("Give each in it a plot of its own"))
                .may("position", whole(
                    "Which one it is to be, from 1: from the top, and on a page a row after the other",
                ))
                .may("beside", text("On a page: put it beside the plot with this id"))
                .may("side", one_of("On which side of that", &["left", "right", "top", "bottom"]))
                .may("to_page", text("Move it to this page: its number or its name"))
                .may("log_x", flag("In the analysis tab: whether x is logarithmic"))
                .may("log_y", flag("In the analysis tab: whether y is logarithmic"))
                .may("minimised", flag("Over time: show only its header"))
        },
        says: |app, input| {
            let plot = input.text("plot").unwrap_or_default();
            tr!("ai-does-arrange", of = plot_called(app, &plot))
        },
        run: arrange,
    },
    Tool {
        name: "set_time_window",
        kind: Kind::Ui,
        always: false,
        about: "Zooms all plots over time to these times, or back to all of them. Give some room \
                around what is to be seen.",
        input: || {
            Fields::none()
                .may("from", number("The first time to be seen"))
                .may("to", number("The last one"))
                .may("series", text("Id of the series whose times these are, where files are \
                                     aligned by when they began or a series was moved"))
                .may("all", flag("Show all times"))
        },
        says: |app, input| match (input.number("from"), input.number("to")) {
            (Ok(Some(from)), Ok(Some(to))) => {
                let time = |t| crate::text::time(t, app.settings.only_seconds);
                tr!("ai-does-time", from = time(from), to = time(to))
            }
            _ => tr!("ai-does-time-all").to_owned(),
        },
        run: window,
    },
    Tool {
        name: "select",
        kind: Kind::Ui,
        always: false,
        about: "Selects a file, a group, a series or what a script made in the tree at the left. The \
                Info panel says what is selected.",
        input: || Fields::none().need("id", text("Its id, as 1, 1:g3, 1:12 or 7:0")),
        says: |app, input| {
            tr!("ai-does-select", of = called(app, &input.text("id").unwrap_or_default()))
        },
        run: |app, input| {
            let of = source_of(app, &input.need("id")?)?;
            app.apply(Action::Select(match of {
                MadeOf::File(file) => Selection::File(file),
                MadeOf::Group(file, group) => Selection::Group(file, group),
                MadeOf::Series(key) => Selection::Series(key),
            }));
            Ok(json!({"selected": id_of(of)}).into())
        },
    },
    Tool {
        name: "run_script",
        kind: Kind::Ui,
        always: false,
        about: "Runs a script on a series, or on what its description says it runs on, shows what it \
                made in the right tab, and returns what it found: highlights with their times, values \
                and places, key figures, or the values of an analysis. A highlights script also plots \
                the series it marks. What stands beside a mark is a setting of it, \"label\", with what \
                is known of each filled in, as {\"label\": \"{highest} {unit}\"}. list_scripts with \
                a kind says what can be set. What was made in the same way before is shown again and \
                not made twice.",
        input: || {
            Fields::none()
                .need("script", text("Its key, as highlights/Standard Tools/peaks"))
                .need("on", texts(
                    "Id of what it runs on, as [\"1:12\"]; or several, and it runs on each by itself. \
                     Where a setting lists the series, one is enough: the first of them, or their file",
                ))
                .may("settings", object(
                    "What is set of it by name, as {\"limit\": 20}; the rest is as usual. A setting \
                     that is a series takes its id, and one that is several a list of ids or of \
                     {\"id\", \"alias\"}",
                ))
                .may("range", one_of(RANGE, &RANGES))
                .may("from", number(FROM))
                .may("to", number("The end of that"))
                .may("name", text("What to call it, if not as the script does"))
                .may("on_map", flag(ON_MAP))
                .may("limit", whole("Return so many highlights or values at the most: 50"))
        },
        says: |app, input| {
            let key = input.text("script").unwrap_or_default();
            let script = script_of(app, &key).map_or(key.clone(), |s| s.title.to_string());
            let set = input.get("settings").and_then(Value::as_object);
            let set = set.into_iter().flatten().map(|(k, v)| format!("{k} = {}", post::shown(v)));
            let set: Vec<String> = set.collect();
            let set = if set.is_empty() { String::new() } else { format!(" ({})", set.join(i18n::between())) };
            let times = match range_of(input) {
                Ok(Some(Range::Times(times))) => {
                    format!(", {}", post::derived::span(times, app.settings.only_seconds))
                }
                _ => String::new(),
            };
            let of = all_called(app, &input.texts("on"));
            let says = tr!("ai-does-run", script = script + &set, of = of);
            says + &times + &and_on_the_map(input)
        },
        run: |app, input| {
            let input = input.0.clone();
            with_scripts(app, move |app| run_script(app, &Input(&input)))
        },
    },
    Tool {
        name: "change_result",
        kind: Kind::Ui,
        always: false,
        about: "Changes what a script made: its settings or its range, and it is made again; its \
                name, or whether highlights are shown. Returns what was found then. To compare two \
                settings run the script twice instead.",
        input: || {
            Fields::none()
                .need("result", text("Id of the result, as 7:0"))
                .may("settings", object("What is to be set by name; the rest stays as it is"))
                .may("defaults", flag("Have all settings as the script has them"))
                .may("range", one_of(RANGE, &RANGES))
                .may("from", number(FROM))
                .may("to", number("The end of that"))
                .may("name", text("What to call it"))
                .may("shown", flag("Whether highlights are shown"))
                .may("on_every_plot", flag("Whether highlights are in every plot over time"))
                .may("again", flag("Make it again though nothing is changed"))
        },
        says: |app, input| {
            tr!("ai-does-change", of = called(app, &input.text("result").unwrap_or_default()))
        },
        run: |app, input| {
            let input = input.0.clone();
            with_scripts(app, move |app| change_result(app, &Input(&input)))
        },
    },
    Tool {
        name: "remove_results",
        kind: Kind::Ui,
        always: false,
        about: "Removes what scripts made, and what was made from that. The scripts and the files \
                stay. Remove only what you made, unless the user asks for more.",
        input: || Fields::none().need("results", texts("Ids of the results, as [\"7:0\"]")),
        says: |app, input| {
            tr!("ai-does-remove", of = all_called(app, &input.texts("results")))
        },
        run: |app, input| {
            let ids = input.texts("results");
            let ids = ids.iter().map(|id| result_of(app, id)).collect::<Result<Vec<_>, _>>()?;
            let mut gone: Vec<FileId> = ids.iter().flat_map(|&id| app.with_results(id)).collect();
            gone.sort_unstable();
            gone.dedup();
            let gone: Vec<String> =
                gone.iter().filter_map(|&id| Some(id_of(app.result(id)?.key()))).collect();
            ids.into_iter().for_each(|id| app.apply(Action::RemoveResult(id)));
            Ok(json!({"removed": gone}).into())
        },
    },
    Tool {
        name: "show_on_map",
        kind: Kind::Ui,
        always: false,
        about: "Opens the geospatial tab and draws series on the map in the colours of their values, \
                along the path they were recorded on. If nobody said which channels are the position, \
                it looks for some with fitting names and units and says which it took. Highlights are \
                on the map with the series they mark.",
        input: || {
            Fields::none()
                .need("series", texts("Ids of the series"))
                .may("remove", flag("Take them off the map instead"))
        },
        says: |app, input| {
            let what = all_called(app, &input.texts("series"));
            match input.flag("remove") {
                Some(true) => tr!("ai-does-off-map", of = what),
                _ => tr!("ai-does-map", of = what),
            }
        },
        run: show_on_map,
    },
    Tool {
        name: "set_position",
        kind: Kind::Ui,
        always: false,
        about: "Says which channels of a file have the position it was recorded at, where that is \
                not known or wrong. All series of the file that had none, or the same, get it too.",
        input: || {
            Fields::none()
                .need("series", text("Id of a series whose place is to be known"))
                .may("x", texts("Id of the channel with the longitude or x. Several are added up"))
                .may("y", texts("Id of the channel with the latitude or y"))
                .may("kind", one_of(
                    "degrees for longitude and latitude, distance for x and y in metres or the like",
                    &["degrees", "distance"],
                ))
                .may("remove", flag("Say that the position is not known"))
        },
        says: |app, input| {
            let of = called(app, &input.text("series").unwrap_or_default());
            let channels = [input.texts("y"), input.texts("x")].concat();
            match input.flag("remove") {
                Some(true) => tr!("ai-does-forget", of = of),
                _ => {
                    tr!("ai-does-position", channels = all_called(app, &channels), of = of)
                },
            }
        },
        run: set_position,
    },
    Tool {
        name: "set_series",
        kind: Kind::Ui,
        always: false,
        about: "Changes how series are shown: name, unit, colour, line, and moved or scaled values; \
                and the name and the colour of highlights. The file stays as it is. Give only \
                what is to change.",
        input: || {
            Fields::none()
                .need("series", texts("Ids of the series, or of one file to give it an alias"))
                .may("alias", text("Another name for it; an empty one takes it away"))
                .may("unit", text("The unit of its values where the file has none, as km/h"))
                .may("show_in", text("Convert the values to this unit, as m/s; \"file\" for that of \
                                      the file"))
                .may("colour", text("A colour as #FF8800, or one of the names the viewer has, as \
                                     Blue 60, or Dark Blue for highlights"))
                .may("colour_by_value", one_of(
                    "Colour the line by its values, on the map too; \"none\" for one colour",
                    &["none", "Viridis", "Plasma", "Inferno", "Turbo", "Carbon Blue", "Carbon Purple",
                        "Carbon Cyan", "Carbon Teal", "Blue to Red", "Red to Cyan", "Purple to Teal"],
                ))
                .may("line", one_of("How samples are joined", &["straight", "staircase"]))
                .may("marks", one_of("Whether samples are marked", &["auto", "on", "off"]))
                .may("shift", number("Move it by so much time"))
                .may("offset", number("Add this to the values, before they are scaled"))
                .may("scale", number("Multiply the values with this"))
                .may("reset", flag("Take shift, offset and scale away first"))
        },
        says: |app, input| {
            let what = all_called(app, &input.texts("series"));
            let mut set: Vec<String> = Vec::new();
            for name in [
                "alias", "unit", "show_in", "colour", "colour_by_value", "line", "marks", "shift",
                "offset", "scale",
            ] {
                if let Some(v) = input.text(name) {
                    let v = if v.parse::<f64>().is_ok() { i18n::localised(v) } else { v };
                    set.push(tr!("ai-set-one", what = name, v = v));
                }
            }
            if input.flag("reset") == Some(true) {
                set.insert(0, tr!("ai-set-reset").to_owned());
            }
            tr!("ai-does-set", of = what, set = set.join(i18n::between()))
        },
        run: set_series,
    },
    Tool {
        name: "page",
        kind: Kind::Ui,
        always: false,
        about: "Pages of the analysis and the kpis tab: add one, open, close, rename or link one. \
                Closing a page of the kpis tab removes the key figures on it.",
        input: || {
            Fields::none()
                .need("do", one_of(
                    "link has the plots on it that are over the same x move together",
                    &["add", "open", "close", "rename", "link", "unlink"],
                ))
                .may("tab", one_of("Of which tab, if not of the open one", &["analysis", "kpis"]))
                .may("page", text("Its number or its name, if not the open one"))
                .may("name", text("The new name"))
        },
        says: |_, input| {
            let page = input.text("page");
            let page = page
                .map_or_else(|| tr!("ai-page-open").to_owned(), |p| tr!("ai-page-of", page = p));
            let does = input.text("do").unwrap_or_default();
            match input.text("name") {
                Some(name) => tr!("ai-does-page-to", does = does, page = page, name = name),
                None => tr!("ai-does-page", does = does, page = page),
            }
        },
        run: page,
    },
    Tool {
        name: "table_view",
        kind: Kind::Ui,
        always: false,
        about: "Changes how a table of the kpis tab is shown: as table, bars or donuts, sorted, or \
                relative to one of its rows or columns.",
        input: || {
            Fields::none()
                .need("table", text("Its id, as k1, or that of key figures in it"))
                .may("shown", one_of("As what", &["table", "bars", "donuts"]))
                .may("by", one_of(
                    "What the bars beside one another, or a donut, are of: all key figures of a row, \
                     or one of all rows",
                    &["row", "kpi"],
                ))
                .may("sort_by", text("The name of a key figure, or \"label\"; \"none\" for as added"))
                .may("largest_first", flag("The other way round"))
                .may("relative_to_row", text("Id of the result whose values the others are divided \
                                              by; \"none\" for no longer"))
                .may("relative_to_column", text("The name of the key figure that the others are \
                                                 divided by; \"none\" for no longer"))
        },
        says: |_, input| match input.text("shown") {
            Some(shown) => tr!("ai-does-table-as", shown = shown),
            None => tr!("ai-does-table").to_owned(),
        },
        run: table_view,
    },
    Tool {
        name: "pin_cursor",
        kind: Kind::Ui,
        always: false,
        about: "Pins a cursor at a time in the plot of a series, which says the value there; or takes \
                those away.",
        input: || {
            Fields::none()
                .need("series", text("Id of the series"))
                .may("time", number("At what time of the series"))
                .may("every_plot", flag("In every plot, not only in that of the series"))
                .may("remove", flag("Take the pinned cursors of this series away"))
        },
        says: |app, input| {
            let of = called(app, &input.text("series").unwrap_or_default());
            match (input.flag("remove"), input.number("time")) {
                (Some(true), _) => tr!("ai-does-unpin", of = of),
                (_, Ok(Some(t))) => {
                    let t = crate::text::time(t, app.settings.only_seconds);
                    tr!("ai-does-pin-at", of = of, t = t)
                }
                _ => tr!("ai-does-pin", of = of),
            }
        },
        run: pin,
    },
    Tool {
        name: "open_file",
        kind: Kind::Ui,
        always: true,
        about: "Opens a measurement file, or adds a DBC file that decodes the CAN frames of an open \
                one. The user is always asked. Use a path that the user gave or that is known.",
        input: || {
            Fields::none()
                .need("path", text("The whole path"))
                .may("decode", text("For a DBC file: the id of the file whose CAN frames it decodes"))
        },
        says: |app, input| {
            let path = input.text("path").unwrap_or_default();
            match input.text("decode") {
                Some(file) => {
                    tr!("ai-does-decode", of = called(app, &file), path = path)
                },
                None => tr!("ai-does-open", path = path),
            }
        },
        run: open_file,
    },
    Tool {
        name: "close_file",
        kind: Kind::Ui,
        always: true,
        about: "Closes a file, with its plots and all that scripts made of it. The user is always \
                asked, and it cannot be undone.",
        input: || Fields::none().need("file", text("Its id, as 1")),
        says: |app, input| {
            let file = called(app, &input.text("file").unwrap_or_default());
            tr!("ai-does-close", file = file)
        },
        run: |app, input| match source_of(app, &input.need("file")?)? {
            MadeOf::File(file) => {
                let name = app.file(file).map(|f| f.name()).unwrap_or_default();
                app.apply(Action::CloseFile(file));
                Ok(json!({"closed": name}).into())
            }
            _ => Err("This needs the id of a file, as 1".to_owned()),
        },
    },
    Tool {
        name: crate::ai::chat::ASK,
        kind: Kind::Talk,
        always: true,
        about: "Asks the user something and waits for the answer. Only where the answer changes what \
                you do and no tool can find it out. Give the likely answers as options: the user can \
                pick one or write another.",
        input: || {
            Fields::none()
                .need("question", text("What to ask, in one or two sentences"))
                .may("options", texts("Two to five short answers to choose from"))
                .may("several", flag("Whether more than one can be chosen"))
        },
        says: |_, input| {
            tr!("ai-does-ask", question = input.text("question").unwrap_or_default())
        },
        // The chat has the answer: it never comes here.
        run: |_, _| Err("The user did not answer".to_owned()),
    },
];

fn object(about: &str) -> Value {
    json!({"type": "object", "description": about})
}

// --- what is said, and what there is -------------------------------------------------------------

fn tab_of(name: &str) -> Result<Tab, String> {
    let is = |tab: &Tab| {
        read::tab_name(*tab).eq_ignore_ascii_case(name) || tab.label().eq_ignore_ascii_case(name)
    };
    let found = Tab::ALL.into_iter().find(is);
    found.ok_or_else(|| format!("There is no tab {name}: there are {}", TABS.join(", ")))
}

fn listed<T: Copy>(name: &str, of: &[(&str, T)]) -> Result<T, String> {
    let found = of.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| *v);
    found.ok_or_else(|| {
        let all: Vec<&str> = of.iter().map(|(n, _)| *n).collect();
        format!("There is no {name} here: there are {}", all.join(", "))
    })
}

/// How a group is drawn, as the tools say it.
pub fn lines_of(arrangement: Arrangement) -> &'static str {
    LINES.iter().find(|(_, a)| *a == arrangement).map_or("stacked", |(name, _)| name)
}

pub fn mode_of(mode: GroupMode) -> &'static str {
    MODES.iter().find(|(_, m)| *m == mode).map_or("stacked", |(name, _)| name)
}

/// The id of a plot, a group or a table.
pub fn plot_id(id: ItemId) -> String {
    use crate::analysis::layout::{is_here, is_table};
    match id {
        id if is_table(id) => format!("k{}", id - Holds::Tables.first()),
        id if is_here(id) => format!("a{}", id - Holds::Plots.first()),
        id => format!("p{id}"),
    }
}

/// The plot that is meant: by its id, or by a series in it.
pub fn plot_of(app: &App, id: &str) -> Result<ItemId, String> {
    let numbered = |mark: char| id.trim().strip_prefix(mark)?.parse::<ItemId>().ok();
    let there = |id: ItemId| {
        let on = |pages: &Pages| pages.item(id).is_some();
        app.pane.model.item(id).is_some() || on(&app.analysis.pages) || on(&app.kpi.pages)
    };
    let meant = numbered('p')
        .or_else(|| Some(numbered('a')?.saturating_add(Holds::Plots.first())))
        .or_else(|| Some(numbered('k')?.saturating_add(Holds::Tables.first())));
    if let Some(item) = meant {
        let none = || format!("There is no plot {id}: get_state has those there are");
        return Some(item).filter(|&item| there(item)).ok_or_else(none);
    }
    let key = series_of(app, id)?;
    let on = |pages: &Pages| pages.all.iter().find_map(|page| page.item_of(key));
    let over_time = || app.pane.model.item_of(key);
    // That of the tab that is open is meant first.
    let found = match app.on_a_page() {
        true => on(&app.analysis.pages).or_else(over_time),
        false => over_time().or_else(|| on(&app.analysis.pages)),
    };
    found.or_else(|| on(&app.kpi.pages)).ok_or_else(|| format!("{id} is not plotted"))
}

/// What is in a plot, for the user.
fn plot_called(app: &App, id: &str) -> String {
    let Ok(item) = plot_of(app, id) else { return called(app, id) };
    let of_pages = || app.analysis.pages.item(item).or_else(|| app.kpi.pages.item(item));
    let members = app.pane.model.item(item).or_else(of_pages).map(|item| item.members.clone());
    let ids: Vec<String> = members.unwrap_or_default().into_iter().map(id_of).collect();
    all_called(app, &ids)
}

/// Do something, or say why the viewer does not: it says that to the AI then, and not to the user.
fn act(app: &mut App, action: Action) -> Result<(), String> {
    let before = std::mem::take(&mut app.notices);
    app.apply(action);
    match std::mem::replace(&mut app.notices, before).pop() {
        Some(said) => Err(said.text),
        None => Ok(()),
    }
}

/// Have the plots over time be seen, alone or under the map.
fn over_time(app: &mut App) {
    if app.on_a_page() || app.on_kpis() {
        app.apply(Action::ShowTab(Tab::TimeSeries));
    }
}

/// Have something be seen on a page of the Analysis tab: on that where it is, or else on the open one.
fn on_a_page(app: &mut App, key: SeriesKey) {
    app.apply(Action::ShowTab(Tab::Analysis));
    let there = app.analysis.pages.all.iter().find(|page| page.contains(key)).map(|page| page.id);
    app.apply(match there {
        Some(_) if app.analysis.pages.active().contains(key) => return,
        Some(page) => Action::Page(Act::Open(page)),
        None => Action::Plot(key),
    });
}

/// Have a series be seen in the plots over time.
fn plot_over_time(app: &mut App, key: SeriesKey) {
    over_time(app);
    app.apply(Action::Plot(key));
    let item = app.pane.model.item_of(key).and_then(|id| app.pane.model.item(id));
    if let Some(id) = item.filter(|item| item.collapsed).map(|item| item.id) {
        app.apply(Action::SetCollapsed(id, false));
    }
}

/// Have what a script made be seen: in its tab, and highlights with what they mark.
pub fn show_result(app: &mut App, id: FileId) {
    let Some(d) = app.result(id) else { return };
    let (key, source) = (d.key(), d.source.series());
    match d.kind {
        ScriptKind::TimeSeries => {
            over_time(app);
            match source.filter(|_| !app.pane.model.contains(key)) {
                Some(source) => app.pane.reveal = Some(app.pane.model.add_below(key, source)),
                None => plot_over_time(app, key),
            }
        }
        ScriptKind::Analysis => on_a_page(app, key),
        ScriptKind::Highlight => {
            app.apply(Action::ShowHighlights(id, true));
            match source {
                Some(source) if app.kind_of(source) == ScriptKind::Analysis => {
                    on_a_page(app, source)
                }
                Some(source) => plot_over_time(app, source),
                // They are on what is plotted already.
                None => over_time(app),
            }
        }
        ScriptKind::Kpi => {
            app.apply(Action::ShowTab(Tab::Kpi));
            let page = app.kpi.pages.all.iter().find(|page| page.contains(key)).map(|page| page.id);
            if let Some(page) = page {
                app.apply(Action::Page(Act::Open(page)));
            }
        }
    }
}

// --- waiting -------------------------------------------------------------------------------------

/// How long a tool waits for samples that are read, before it says that they still are.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// Go on once the scripts were read as they are in the folder now.
pub fn with_scripts(
    app: &mut App,
    then: impl FnOnce(&mut App) -> Result<Step, String> + 'static,
) -> Result<Step, String> {
    app.want_scripts();
    if app.post.registry != Registry::Loading {
        return then(app);
    }
    let (mut then, mut later) = (Some(then), None::<Later>);
    Ok(Step::Later(
        Later::new(move |app| {
            if let Some(later) = &mut later {
                return (later.poll)(app);
            }
            if app.post.registry == Registry::Loading {
                return None;
            }
            match then.take()?(app) {
                Err(why) => Some(Err(why)),
                Ok(Step::Done(done)) => Some(Ok(done)),
                Ok(Step::Later(mut more)) => {
                    let now = (more.poll)(app);
                    later = Some(more);
                    now
                }
            }
        })
        .or_stop(App::stop_scripts),
    ))
}

/// Return something once what was plotted is there, with what of it could not be read.
fn once_there(keys: Vec<SeriesKey>, then: impl FnOnce(&App) -> Value + 'static) -> Step {
    let (since, mut then) = (Instant::now(), Some(then));
    Step::Later(Later::new(move |app| {
        let waits = |key: &&SeriesKey| match app.result(key.file) {
            Some(d) if d.busy() => true,
            Some(d) if d.failure.is_some() => false,
            _ => matches!(app.data.get(key), None | Some(SeriesData::Loading)),
        };
        let slow = keys.iter().filter(waits).count();
        if slow > 0 && since.elapsed() < PATIENCE {
            return None;
        }
        let mut out = then.take()?(app);
        let failed = keys.iter().filter_map(|&key| {
            let why =
                match (app.result(key.file).and_then(|d| d.failure.as_ref()), app.data.get(&key)) {
                    (Some(failure), _) => failure.text.clone(),
                    (_, Some(SeriesData::Failed(why))) => why.clone(),
                    _ => return None,
                };
            Some(json!({"id": id_of(key), "why": why}))
        });
        let failed: Vec<Value> = failed.collect();
        if !failed.is_empty() {
            out["failed"] = json!(failed);
        }
        if slow > 0 {
            out["still_being_read"] = json!(slow);
        }
        Some(Ok(out.into()))
    }))
}

/// What several results are, once each is made.
fn results(ids: Vec<FileId>, limit: usize) -> Step {
    if let [id] = ids[..] {
        return read::result(id, 0, limit);
    }
    let mut left = ids.into_iter();
    let mut now: Option<(FileId, Later)> = None;
    let mut told: Vec<String> = Vec::new();
    Step::Later(
        Later::new(move |app| loop {
            let Some((id, later)) = &mut now else {
                let Some(id) = left.next() else {
                    let all = format!("{{\"results\":[{}]}}", told.join(","));
                    return Some(Ok(cut(all).into()));
                };
                match read::result(id, 0, limit) {
                    Step::Later(later) => now = Some((id, later)),
                    Step::Done(done) => told.push(done.text),
                }
                continue;
            };
            let key = SeriesKey { file: *id, series: SeriesId(0) };
            match (later.poll)(app)? {
                Ok(done) => told.push(done.text),
                Err(why) => told.push(json!({"id": id_of(key), "failed": why}).to_string()),
            }
            now = None;
        })
        .or_stop(App::stop_scripts),
    )
}

// --- plots ---------------------------------------------------------------------------------------

/// Where some series are plotted.
fn plotted(app: &App, keys: &[SeriesKey]) -> Value {
    let on = |key: SeriesKey| {
        let over_time = app.pane.model.item_of(key);
        over_time.or_else(|| app.analysis.pages.all.iter().find_map(|page| page.item_of(key)))
    };
    let all = keys.iter().map(|&key| json!({"id": id_of(key), "plot": on(key).map(plot_id)}));
    json!({"tab": read::tab_name(app.tab), "plotted": all.collect::<Vec<_>>()})
}

fn plot(app: &mut App, input: &Input) -> Result<Step, String> {
    let mut keys = Vec::new();
    for key in all_series_of(app, input, "series")? {
        // Highlights are in the plot of what they mark, and stand for that.
        let marked = match app.result(key.file).filter(|d| d.kind == ScriptKind::Highlight) {
            Some(d) => {
                let of = d.source.series();
                of.ok_or_else(|| {
                    format!(
                        "{} marks times of {}, and is on the plots of all that is in it: plot some \
                         series of that",
                        id_of(key),
                        id_of(d.source)
                    )
                })?
            }
            None => key,
        };
        if !keys.contains(&marked) {
            keys.push(marked);
        }
    }
    let mode = input.text("together").map(|name| listed(&name, &MODES)).transpose()?;
    let (mut timed, mut paged) = (Vec::new(), Vec::new());
    for &key in &keys {
        let id = id_of(key);
        match app.kind_of(key) {
            ScriptKind::Highlight => unreachable!("they were turned into what they mark above"),
            ScriptKind::Kpi => {
                return Err(format!(
                    "{id} is key figures, which are in the tables of the kpis tab: \
                                    show_tab opens that"
                ))
            }
            _ if !app.info(key).is_some_and(|s| s.dtype.is_plottable()) => {
                return Err(format!("{id} has no numbers that could be plotted"))
            }
            ScriptKind::TimeSeries => timed.push(key),
            ScriptKind::Analysis => paged.push(key),
        }
    }
    for (keys, on_page) in [(paged, true), (timed, false)] {
        if keys.is_empty() {
            continue;
        }
        match on_page {
            true => app.apply(Action::ShowTab(Tab::Analysis)),
            false => over_time(app),
        }
        match mode.filter(|_| keys.len() > 1) {
            Some(mode) => {
                // Those that are plotted already come out of where they are.
                keys.iter().for_each(|&key| app.apply(Action::Unplot(key)));
                app.apply(Action::PlotGroup(keys, mode));
            }
            None if on_page => keys.into_iter().for_each(|key| on_a_page(app, key)),
            None => keys.into_iter().for_each(|key| plot_over_time(app, key)),
        }
    }
    let of = keys.clone();
    Ok(once_there(keys, move |app| plotted(app, &of)))
}

fn unplot(app: &mut App, input: &Input) -> Result<Step, String> {
    let mut items: Vec<ItemId> = Vec::new();
    for id in input.texts("plots") {
        let item = plot_of(app, &id)?;
        if crate::analysis::layout::is_table(item) {
            return Err(format!("{id} is a table of key figures: remove_results takes those away"));
        }
        items.push(item);
    }
    if input.flag("all") == Some(true) {
        items.extend(app.pane.model.items.iter().map(|item| item.id));
    }
    let keys = match input.get("series") {
        Some(_) => all_series_of(app, input, "series")?,
        None => Vec::new(),
    };
    if items.is_empty() && keys.is_empty() {
        return match input.flag("all") {
            Some(true) => Ok(json!({"note": "Nothing was plotted over time"}).into()),
            _ => Err("Give \"series\", \"plots\" or \"all\"".to_owned()),
        };
    }
    let count = |app: &App| app.pane.model.count() + app.analysis.pages.plotted().len();
    let before = count(app);
    items.into_iter().for_each(|id| app.apply(Action::RemoveItem(id)));
    for key in keys {
        if !app.pane.model.remove(key) {
            app.analysis.pages.take_off(key);
        }
    }
    let gone = before - count(app);
    match gone {
        0 => Err("None of these was plotted".to_owned()),
        _ => Ok(json!({"taken_away": gone, "left_over_time": app.pane.model.count()}).into()),
    }
}

/// Which page is meant: by its number, or by its name.
fn page_of(pages: &Pages, is: &str) -> Result<PageId, String> {
    let numbered = is.parse::<usize>().ok().and_then(|n| pages.all.get(n.checked_sub(1)?));
    let named = || pages.all.iter().find(|page| page.name.eq_ignore_ascii_case(is));
    numbered.or_else(named).map(|page| page.id).ok_or_else(|| {
        let all: Vec<&str> = pages.all.iter().map(|page| page.name.as_str()).collect();
        format!("There is no page {is}: there are {}", all.join(", "))
    })
}

/// Draw the lines of a group as an AI calls that, over time or on a page.
fn draw_lines(app: &mut App, id: ItemId, lines: &str) -> Result<(), String> {
    match crate::analysis::layout::is_here(id) {
        true => act(app, Action::Page(Act::Arrange(id, listed(lines, &LINES)?))),
        false => {
            app.apply(Action::SetMode(id, listed(lines, &MODES)?));
            Ok(())
        }
    }
}

fn arrange(app: &mut App, input: &Input) -> Result<Step, String> {
    use crate::analysis::layout::{is_here, is_table};
    let id = plot_of(app, &input.need("plot")?)?;
    let over = !is_here(id) && !is_table(id);
    match id {
        id if is_table(id) => app.apply(Action::ShowTab(Tab::Kpi)),
        id if is_here(id) => app.apply(Action::ShowTab(Tab::Analysis)),
        _ => over_time(app),
    }
    let pages = |app: &App| match is_table(id) {
        true => app.kpi.pages.clone(),
        false => app.analysis.pages.clone(),
    };
    let same_kind = |other: ItemId| {
        let of = |id| (is_here(id), is_table(id));
        match of(other) == of(id) {
            true => Ok(other),
            false => Err("Those two are in different tabs".to_owned()),
        }
    };
    let mut did = false;
    if let Some(lines) = input.text("lines") {
        if is_table(id) {
            return Err("A table has no lines: table_view changes how it is shown".to_owned());
        }
        draw_lines(app, id, &lines)?;
        did = true;
    }
    if let Some(other) = input.text("join") {
        let other = same_kind(plot_of(app, &other)?)?;
        if other == id {
            return Err("A plot cannot be joined with itself".to_owned());
        }
        match over {
            true => app.apply(Action::Drop(Dragged::Item(id), Target::Join(other))),
            false => {
                let page =
                    pages(app).page_of(other).map(|page| page.id).ok_or("It is on no page")?;
                act(app, Action::Page(Act::Put(Dragged::Item(id), page, Place::Join(other))))?;
            }
        }
        // What was said of the lines is of the group that it is in now.
        if let Some(lines) = input.text("lines") {
            draw_lines(app, other, &lines)?;
        }
        did = true;
    }
    if let Some(series) = input.text("take_out") {
        let key = series_of(app, &series)?;
        match is_table(id) {
            true => {
                let page = pages(app).page_of(id).map(|page| page.id).ok_or("It is on no page")?;
                let what = Dragged::Member(id, key);
                act(app, Action::Page(Act::Put(what, page, Place::Anywhere)))?;
            }
            false => act(app, Action::Detach(id, key))?,
        }
        did = true;
    }
    if input.flag("ungroup") == Some(true) {
        if is_table(id) {
            return Err("Take single results out of a table with \"take_out\"".to_owned());
        }
        act(app, Action::Ungroup(id))?;
        did = true;
    }
    if let Some(at) = input.number("position")? {
        let at = at.max(1.0) as usize - 1;
        if over {
            // It leaves a gap where it was, if that is before where it goes.
            let from = app.pane.model.index_of(id).unwrap_or_default();
            let at = at.min(app.pane.model.items.len()) + usize::from(from < at);
            app.apply(Action::Drop(Dragged::Item(id), Target::Insert(at)));
        } else {
            app.apply(Action::Page(Act::Order(id, at)));
        }
        did = true;
    }
    if let Some(page) = input.text("to_page") {
        if over {
            return Err("The plots over time have no pages".to_owned());
        }
        let page = page_of(&pages(app), &page)?;
        act(app, Action::Page(Act::Put(Dragged::Item(id), page, Place::Anywhere)))?;
        app.apply(Action::Page(Act::Open(page)));
        did = true;
    }
    if let Some(other) = input.text("beside") {
        if over {
            return Err("Plots over time are below one another: use \"position\"".to_owned());
        }
        let other = same_kind(plot_of(app, &other)?)?;
        let sides = [
            ("right", Side::Right),
            ("left", Side::Left),
            ("top", Side::Top),
            ("bottom", Side::Bottom),
        ];
        let side = input.text("side").map_or(Ok(Side::Right), |side| listed(&side, &sides))?;
        let page = pages(app).page_of(other).map(|page| page.id).ok_or("It is on no page")?;
        act(app, Action::Page(Act::Put(Dragged::Item(id), page, Place::Beside(other, side))))?;
        did = true;
    }
    for (axis, name) in ["log_x", "log_y"].into_iter().enumerate() {
        if let Some(yes) = input.flag(name) {
            if !is_here(id) {
                return Err("Only plots in the analysis tab can have logarithmic axes".to_owned());
            }
            app.apply(Action::Page(Act::Log(id, axis, yes)));
            did = true;
        }
    }
    if let Some(yes) = input.flag("minimised") {
        if !over {
            return Err("Only plots over time can be minimised".to_owned());
        }
        app.apply(Action::SetCollapsed(id, yes));
        did = true;
    }
    if !did {
        return Err("Say what is to change of it".to_owned());
    }
    // As it is now, of the tab it is in.
    let all = read::state(app);
    let part = match id {
        id if is_table(id) => "kpi_pages",
        id if is_here(id) => "analysis_pages",
        _ => "plots",
    };
    Ok(json!({part: all.get(part)}).into())
}

/// How much later a series is plotted than its own times say.
fn plotted_later(app: &App, key: SeriesKey) -> f64 {
    let offsets = app.file_offsets(app.pane.align_starts);
    app.transform(key).shift + offsets.get(&key.file).copied().unwrap_or(0.0)
}

fn window(app: &mut App, input: &Input) -> Result<Step, String> {
    if app.pane.model.is_empty() {
        return Err("Nothing is plotted over time: plot something first".to_owned());
    }
    let (from, to) = (input.number("from")?, input.number("to")?);
    let all = input.flag("all") == Some(true) || (from.is_none() && to.is_none());
    if all {
        over_time(app);
        app.apply(Action::FitAll);
        return Ok(json!({"shown": "all times", "all": app.pane.extent}).into());
    }
    let later = match input.text("series") {
        Some(id) => plotted_later(app, series_of(app, &id)?),
        None => 0.0,
    };
    let whole = app.pane.extent;
    let from = from.map(|t| t + later).or(whole.map(|[a, _]| a)).ok_or("\"from\" is missing")?;
    let to = to.map(|t| t + later).or(whole.map(|[_, b]| b)).ok_or("\"to\" is missing")?;
    if from >= to {
        return Err("\"from\" has to be before \"to\"".to_owned());
    }
    if let Some([a, b]) = whole.filter(|[a, b]| to < *a || from > *b) {
        return Err(format!("Nothing is plotted there: the plots have times from {a} to {b}"));
    }
    over_time(app);
    app.apply(Action::SetWindow([from, to]));
    Ok(json!({"shown": [super::time(from), super::time(to)]}).into())
}

fn pin(app: &mut App, input: &Input) -> Result<Step, String> {
    let key = series_of(app, &input.need("series")?)?;
    if input.flag("remove") == Some(true) {
        app.apply(Action::Unpin(vec![key]));
        return Ok(json!({"pinned": app.pane.pins.len()}).into());
    }
    if app.kind_of(key) != ScriptKind::TimeSeries {
        return Err("Only a series over time can have a pinned cursor".to_owned());
    }
    let time = input.number("time")?.ok_or("\"time\" is missing")?;
    plot_over_time(app, key);
    let time = time + plotted_later(app, key);
    app.apply(Action::Pin(Pin { time, key, everywhere: input.flag("every_plot") == Some(true) }));
    Ok(once_there(vec![key], move |app| {
        let value = app.samples_of(key).map(|_| ());
        json!({"pinned": app.pane.pins.len(), "plotted": value.is_some()})
    }))
}

// --- scripts -------------------------------------------------------------------------------------

/// What a script's settings are to be, out of what a model wrote.
fn settings_of(
    app: &App,
    source: MadeOf,
    script: &Script,
    given: Option<&Value>,
) -> Result<Changed, String> {
    let mut out = Changed::new();
    let parsed;
    let given = match given {
        // Some write an object as a text.
        Some(Value::String(text)) => {
            parsed =
                serde_json::from_str::<Value>(text).map_err(|e| format!("\"settings\": {e}"))?;
            Some(&parsed)
        }
        given => given,
    };
    let Some(given) = given else { return Ok(out) };
    let given = given.as_object().ok_or("\"settings\" has to be an object, as {\"limit\": 20}")?;
    for (name, v) in given {
        let is = |s: &&post::Setting| {
            s.name == *name || s.title.every().any(|title| title.eq_ignore_ascii_case(name))
        };
        let Some(setting) = script.settings.iter().find(is) else {
            let all: Vec<&str> = script.settings.iter().map(|s| s.name.as_str()).collect();
            return Err(match all.is_empty() {
                true => format!("{} has no settings", script.key),
                false => format!("{} has no {name}: it has {}", script.key, all.join(", ")),
            });
        };
        let wrong = |is: &str| format!("\"{name}\" has to be {is}, and {v} is not");
        let as_number = || match v {
            Value::Number(n) => n.as_f64(),
            Value::String(text) => text.trim().parse::<f64>().ok(),
            _ => None,
        };
        let value = match &setting.kind {
            post::Kind::Bool => match v {
                Value::Bool(yes) => json!(yes),
                v if post::said(v).eq_ignore_ascii_case("true") => json!(true),
                v if post::said(v).eq_ignore_ascii_case("false") => json!(false),
                _ => return Err(wrong("true or false")),
            },
            post::Kind::Int => {
                let n = as_number().filter(|n| n.fract() == 0.0 && n.abs() < 9e15);
                json!(n.ok_or_else(|| wrong("a whole number"))? as i64)
            }
            post::Kind::Float => {
                json!(as_number().filter(|n| n.is_finite()).ok_or_else(|| wrong("a number"))?)
            }
            // Several of something are written with commas between them, which some give as a list.
            post::Kind::Text => match v {
                Value::Array(all) if all.iter().all(|v| !v.is_array() && !v.is_object()) => {
                    json!(all.iter().map(post::said).collect::<Vec<_>>().join(", "))
                }
                v => json!(post::said(v)),
            },
            post::Kind::Choice(all) => {
                let said = post::said(v);
                let is = |c: &&Spoken| c.every().any(|c| c.eq_ignore_ascii_case(said.trim()));
                let found = all.iter().find(is).map(Spoken::original);
                let there: Vec<&str> = all.iter().map(Spoken::original).collect();
                json!(found.ok_or_else(|| wrong(&format!("one of {}", there.join(", "))))?)
            }
            post::Kind::Channel(_) => {
                let key = series_of(app, &post::said(v))?;
                if key.file != app.root(source.file()) {
                    let id = id_of(key);
                    return Err(format!("\"{name}\" has to be of the same file, and {id} is not"));
                }
                let of = app.info(key).map(|s| s.name.clone()).unwrap_or_default();
                post::channel(key.series, &of)
            }
            post::Kind::Channels => {
                let all: Vec<Value> = match v {
                    Value::Array(all) => all.clone(),
                    Value::String(ids) => ids.split(',').map(|id| json!(id.trim())).collect(),
                    one => vec![one.clone()],
                };
                let one = |v: &Value| series_listed(app, source, setting, name, v);
                chosen::list(&all.iter().map(one).collect::<Result<Vec<_>, _>>()?)
            }
        };
        out.insert(setting.name.clone(), value);
    }
    Ok(out)
}

/// One of the series a setting lists: its id, or {"id", "alias"}.
fn series_listed(
    app: &App,
    source: MadeOf,
    setting: &post::Setting,
    name: &str,
    given: &Value,
) -> Result<chosen::Listed, String> {
    let id = given.get("id").unwrap_or(given);
    let key = series_of(app, &post::said(id))?;
    let id = id_of(key);
    let own = source == key.into();
    if !own && key.file != app.root(source.file()) {
        return Err(format!("\"{name}\" has to be of the same file, and {id} is not"));
    }
    if !app.info(key).is_some_and(|s| setting.fits(s)) {
        return Err(format!("\"{name}\" cannot be {id}: the script does not take such values"));
    }
    let listed = app.listed(source, (!own).then_some(key.series));
    let mut listed = listed.ok_or_else(|| format!("{id} is not there any more"))?;
    if let Some(alias) = given.get("alias").and_then(Value::as_str) {
        listed.alias = alias.trim().to_owned();
    }
    Ok(listed)
}

fn range_of(input: &Input) -> Result<Option<Range>, String> {
    let ranges = [("whole", Range::Whole), ("time_window", Range::Window)];
    match (input.number("from")?, input.number("to")?) {
        (None, None) => input.text("range").map(|name| listed(&name, &ranges)).transpose(),
        (Some(from), Some(to)) if from < to => Ok(Some(Range::Times([from, to]))),
        (Some(_), Some(_)) => Err("\"from\" has to be before \"to\"".to_owned()),
        _ => Err("Give both \"from\" and \"to\"".to_owned()),
    }
}

pub fn run_script(app: &mut App, input: &Input) -> Result<Step, String> {
    if let Registry::Failed(why) = &app.post.registry {
        return Err(format!("Python cannot run the scripts: {}", why.text));
    }
    let script = script_of(app, &input.need("script")?)?.clone();
    if let Some(error) = &script.error {
        return Err(format!("{} cannot be used: {}", script.key, error.text));
    }
    let on = input.texts("on");
    let on = on.iter().map(|id| source_of(app, id)).collect::<Result<Vec<_>, _>>()?;
    if on.is_empty() {
        return Err("\"on\" has to name what it runs on".to_owned());
    }
    let on_map = input.flag("on_map") == Some(true);
    if on_map && script.kind != ScriptKind::Highlight {
        return Err("\"on_map\" is for highlights: call show_on_map with what this one made".into());
    }
    let marked: Vec<SeriesKey> = on.iter().filter_map(|of| of.series()).collect();
    let range = range_of(input)?.unwrap_or_default();
    let alias = input.text("name").unwrap_or_default();
    let limit = input.count("limit", if on.len() > 1 { 20 } else { 50 }, 1000)?;
    // Nothing is made until all of it can be.
    let mut orders = Vec::new();
    for source in on {
        let id = id_of(source);
        if !app.input_of(source).is_some_and(|given| script.takes(given)) {
            let on = read::runs_on(script.input);
            return Err(format!("{} runs on {on}, and {id} is not that", script.key));
        }
        if !app.can_process(source) {
            return Err(format!("{id} has no numbers a script could work with"));
        }
        if range != Range::Whole && !app.can_be_limited(script.kind, source) {
            return Err(format!(
                "{} is always of the whole of it: leave out \"range\", \"from\" and \"to\"",
                script.key
            ));
        }
        let settings = settings_of(app, source, &script, input.get("settings"))?;
        let (script, alias) = (script.key.clone(), alias.clone());
        orders.push(Order { source, script, settings, range, alias });
    }
    let mut ids = Vec::new();
    for order in orders {
        let settings = app.settled(&order, &script);
        let there = app.post.results.iter().find(|d| {
            (d.source, &d.script, d.range) == (order.source, &order.script, order.range)
                && d.settings == settings
                && d.failure.is_none()
        });
        let id = match there.map(|d| d.id) {
            Some(id) => {
                if !order.alias.is_empty() {
                    let key = SeriesKey { file: id, series: SeriesId(0) };
                    app.apply(Action::SetAlias(Named::Series(key), order.alias));
                }
                id
            }
            None => {
                let kind = script.kind;
                if kind == ScriptKind::TimeSeries {
                    over_time(app);
                }
                let before = app.post.results.len();
                app.apply(Action::AddOrder(order));
                let new = app.post.results.get(before).map(|d| d.id);
                new.ok_or("It cannot be run on that")?
            }
        };
        show_result(app, id);
        ids.push(id);
    }
    let made = results(ids, limit);
    Ok(if on_map { with_map(app, marked, made) } else { made })
}

/// Show some series on the map as well, before it is told what a script found in them: with where
/// each of it was, then. If they were nowhere, that is said beside what was found.
fn with_map(app: &mut App, keys: Vec<SeriesKey>, made: Step) -> Step {
    let mut map = to_map(app, keys);
    let mut shown: Option<Value> = None;
    let mut made = Some(made);
    Step::Later(
        Later::new(move |app| {
            if shown.is_none() {
                let done = match &mut map {
                    Err(why) => Err(why.clone()),
                    Ok(Step::Done(done)) => Ok(done.clone()),
                    Ok(Step::Later(later)) => (later.poll)(app)?,
                };
                shown = Some(match done {
                    Ok(done) => {
                        let mut all = serde_json::from_str(&done.text).unwrap_or(Value::Null);
                        if let Some(all) = all.as_object_mut() {
                            // The places are told with what was found.
                            all.remove("next");
                        }
                        all
                    }
                    Err(why) => json!(why),
                });
            }
            let done = match made.as_mut()? {
                Step::Done(done) => Ok(done.clone()),
                Step::Later(later) => (later.poll)(app)?,
            };
            Some(done.map(|mut done| {
                let map = shown.take().unwrap_or(Value::Null);
                done.text = match serde_json::from_str(&done.text) {
                    Ok(Value::Object(mut all)) => {
                        all.insert("map".into(), map);
                        Value::Object(all).to_string()
                    }
                    // It was too long, and is cut.
                    _ => format!("{}\nOn the map: {map}", done.text),
                };
                done
            }))
        })
        .or_stop(App::stop_scripts),
    )
}

fn change_result(app: &mut App, input: &Input) -> Result<Step, String> {
    let id = result_of(app, &input.need("result")?)?;
    let d = app.result(id).ok_or("It is gone")?;
    let (key, source, kind) = (d.key(), d.source, d.kind);
    let script = app.post.script(&d.script).cloned();
    if let Some(range) = range_of(input)? {
        if !app.can_be_limited(kind, source) {
            return Err("What it is of cannot be limited".to_owned());
        }
        app.apply(Action::SetRange(id, range));
    }
    if input.flag("defaults") == Some(true) {
        app.apply(Action::SetResult(id, None));
    }
    if let Some(given) = input.get("settings") {
        let script = script.ok_or("Its script is not there any more")?;
        for set in settings_of(app, source, &script, Some(given))? {
            app.apply(Action::SetResult(id, Some(set)));
        }
    }
    if let Some(name) = input.text("name") {
        app.apply(Action::SetAlias(Named::Series(key), name));
    }
    if let Some(yes) = input.flag("shown") {
        app.apply(Action::ShowHighlights(id, yes));
    }
    if let Some(yes) = input.flag("on_every_plot") {
        app.apply(Action::AttachHighlights(id, yes));
    }
    if input.flag("again") == Some(true) {
        app.apply(Action::RunResult(id));
    }
    if input.flag("shown") != Some(false) {
        show_result(app, id);
    }
    Ok(read::result(id, 0, 50))
}

// --- the map -------------------------------------------------------------------------------------

/// The path of a series, which is looked for if nobody said it; and what was found then.
fn path_for(app: &mut App, key: SeriesKey) -> Result<(PathKey, bool), String> {
    if let Some(path) = app.path_of(key) {
        return Ok((path, false));
    }
    let id = id_of(key);
    let (file, time) = app
        .time_of(key)
        .ok_or_else(|| format!("{id} is not over the time of a file, so it was nowhere"))?;
    let found = app.likely_position(file, time).ok_or(
        "Nobody said where this was recorded, and no channels look like a position. Look for some \
         with find_series (lat, lon, gps, x, y), or ask the user; set_position takes them",
    )?;
    app.apply(Action::SetPosition(file, time, Some(found), true));
    app.path_of(key)
        .map(|path| (path, true))
        .ok_or_else(|| "Its position cannot be used".to_owned())
}

/// What there is of some paths, once they are read. If one cannot be a position, `before` is put
/// back: the position that a time of a file had before.
fn once_mapped(
    paths: Vec<PathKey>,
    guessed: bool,
    before: Option<(FileId, TimeBaseId, Option<Channels>)>,
) -> Step {
    let since = Instant::now();
    Step::Later(Later::new(move |app| {
        let mut all = Vec::new();
        for path in &paths {
            let mut out = Map::from_iter([
                ("channels".to_owned(), json!(app.position_name(path).text())),
                (
                    "ids".to_owned(),
                    json!([&path.channels.y, &path.channels.x].map(|ids| {
                        let id = |&series: &SeriesId| id_of(SeriesKey { file: path.file, series });
                        ids.iter().map(id).collect::<Vec<_>>()
                    })),
                ),
            ]);
            match app.geo.state(path) {
                Some(PathState::Ready(track)) => {
                    let far = track.length();
                    out.insert("length".into(), json!(geo::distance(far, app.geo.in_metres(path))));
                }
                Some(PathState::Failed(why)) => {
                    let name = app.position_name(path);
                    let failed = format!("{} cannot be its position: {why}", name.text());
                    if let Some((file, time, before)) = before.clone() {
                        app.apply(Action::SetPosition(file, time, before, true));
                    }
                    return Some(Err(failed));
                }
                _ if since.elapsed() < PATIENCE => return None,
                _ => _ = out.insert("note".into(), json!("it is still being read")),
            }
            all.push(Value::Object(out));
        }
        let on: Vec<String> = app.geo.on_map().iter().map(|&key| id_of(key)).collect();
        let mut out = json!({"tab": read::tab_name(app.tab), "on_the_map": on, "position": all});
        if guessed {
            out["note"] = json!(
                "Nobody had said the position: these channels were taken by their \
                                 names and units. Tell the user which"
            );
        }
        // What was found before has places now, which nobody was told of yet.
        let marks = app.post.results.iter().filter(|d| {
            d.kind == ScriptKind::Highlight
                && !d.highlights().is_empty()
                && d.source.series().is_some_and(|key| app.geo.on_map().contains(&key))
        });
        let marks: Vec<String> = marks.map(|d| id_of(d.key())).collect();
        if !marks.is_empty() {
            out["next"] = json!(format!(
                "read_result tells where the highlights of {} are, to be told to the user",
                marks.join(", ")
            ));
        }
        Some(Ok(out.into()))
    }))
}

fn show_on_map(app: &mut App, input: &Input) -> Result<Step, String> {
    let keys = all_series_of(app, input, "series")?;
    if input.flag("remove") == Some(true) {
        keys.into_iter().for_each(|key| app.apply(Action::TakeOffMap(key)));
        let on: Vec<String> = app.geo.on_map().iter().map(|&key| id_of(key)).collect();
        return Ok(json!({"on_the_map": on}).into());
    }
    // Highlights are on it with what they mark.
    let of = |key: SeriesKey| match app.result(key.file) {
        Some(d) if d.kind == ScriptKind::Highlight => d.source.series().unwrap_or(key),
        _ => key,
    };
    let keys: Vec<SeriesKey> = keys.into_iter().map(of).collect();
    to_map(app, keys)
}

/// Show series on the map, over the position that is said or likely.
fn to_map(app: &mut App, keys: Vec<SeriesKey>) -> Result<Step, String> {
    if let Some(&key) = keys.iter().find(|&&key| !app.plottable(key)) {
        return Err(format!("{} is no series of numbers over time", id_of(key)));
    }
    let (mut paths, mut guessed) = (Vec::new(), false);
    for &key in &keys {
        let (path, found) = path_for(app, key)?;
        guessed |= found;
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    app.apply(Action::ShowTab(Tab::Geospatial));
    app.apply(Action::AddToMap(keys));
    Ok(once_mapped(paths, guessed, None))
}

fn set_position(app: &mut App, input: &Input) -> Result<Step, String> {
    let key = series_of(app, &input.need("series")?)?;
    let (file, time) = app.time_of(key).ok_or("That is not over the time of a file")?;
    if input.flag("remove") == Some(true) {
        app.apply(Action::SetPosition(file, time, None, true));
        return Ok(json!({"position": null}).into());
    }
    let mut channels = [Vec::new(), Vec::new()];
    let mut angles = false;
    for (name, found) in ["x", "y"].into_iter().zip(&mut channels) {
        for key in all_series_of(app, input, name)? {
            if key.file != file {
                return Err(format!("{} is of another file", id_of(key)));
            }
            angles |= units::classify(&app.unit_of(key)) == Some(units::Measure::Angle);
            found.push(key.series);
        }
    }
    let kinds = [("degrees", geo::Kind::LatLon), ("distance", geo::Kind::Plane)];
    let kind = match input.text("kind") {
        Some(kind) => listed(&kind, &kinds)?,
        None if angles => geo::Kind::LatLon,
        None => return Err("Say with \"kind\" whether these are degrees or distances".to_owned()),
    };
    let [x, y] = channels;
    let before = app.position(file, time).map(|c| (**c).clone());
    app.apply(Action::SetPosition(file, time, Some(Channels { kind, x, y }), true));
    app.apply(Action::ShowTab(Tab::Geospatial));
    // A path is drawn for what is plotted or on the map.
    if !app.shown_series().contains(&key) && app.plottable(key) {
        app.apply(Action::AddToMap(vec![key]));
    }
    let path = app.path_of(key).ok_or("The position cannot be used")?;
    Ok(once_mapped(vec![path], false, Some((file, time, before))))
}

// --- how series are shown --------------------------------------------------------------------------

fn colour_of(app: &App, key: SeriesKey, name: &str) -> Result<LineColour, String> {
    let all = app.choices_for(key);
    if let Some((_, colour, _)) = all.iter().find(|(n, ..)| n.eq_ignore_ascii_case(name)) {
        return Ok(*colour);
    }
    let hex = name.trim().trim_start_matches('#');
    let parts = (hex.len() == 6 && hex.is_ascii()).then(|| u32::from_str_radix(hex, 16).ok());
    match parts.flatten() {
        Some(c) => Ok(LineColour::Custom(egui::Color32::from_rgb(
            (c >> 16) as u8,
            (c >> 8) as u8,
            c as u8,
        ))),
        None => {
            let all: Vec<&str> = all.iter().map(|(name, ..)| name.as_str()).collect();
            Err(format!(
                "There is no colour {name}: write it as #FF8800, or one of {}",
                all.join(", ")
            ))
        }
    }
}

fn set_series(app: &mut App, input: &Input) -> Result<Step, String> {
    let ids = input.texts("series");
    if let ([id], Some(Value::String(alias))) = (&ids[..], input.get("alias")) {
        if let MadeOf::File(file) = source_of(app, id)? {
            app.apply(Action::SetAlias(Named::File(file), alias.trim().to_owned()));
            return Ok(json!({"id": id, "alias": alias.trim()}).into());
        }
    }
    let keys = all_series_of(app, input, "series")?;
    let known = [
        "alias",
        "unit",
        "show_in",
        "colour",
        "colour_by_value",
        "line",
        "marks",
        "shift",
        "offset",
        "scale",
        "reset",
    ];
    if known.iter().all(|name| input.get(name).is_none()) {
        return Err(format!("Say what is to change: {}", known.join(", ")));
    }
    let moves = ["unit", "show_in", "shift", "offset", "scale", "reset"];
    if let Some(name) = moves.iter().find(|name| input.get(name).is_some()) {
        if let Some(&key) = keys.iter().find(|&&key| !app.has_values(key)) {
            return Err(format!(
                "{} has no values of its own, so \"{name}\" does nothing to it. Highlights follow \
                 the series they were found in: change that one",
                id_of(key)
            ));
        }
    }
    // All of it is looked at before any of it is done.
    let mut acts: Vec<Action> = Vec::new();
    if let Some(Value::String(alias)) = input.get("alias") {
        if keys.len() > 1 && !alias.trim().is_empty() {
            return Err(
                "Several series cannot have the same alias: name them one by one".to_owned()
            );
        }
        acts.extend(
            keys.iter().map(|&k| Action::SetAlias(Named::Series(k), alias.trim().to_owned())),
        );
    }
    let unit = input.text("unit").map(|unit| (Unit::from_raw(&unit), unit));
    if let Some((unit, written)) = &unit {
        if units::says_nothing(unit) {
            return Err(format!(
                "{written} is no unit the viewer knows. Write it as m/s^2 or kN.m"
            ));
        }
        for &key in &keys {
            let has = app.info(key).map(|s| s.unit.clone()).unwrap_or_else(Unit::none);
            if !units::says_nothing(&has) {
                return Err(format!(
                    "{} is in {}, as the file says, and that stays. \"show_in\" converts it",
                    id_of(key),
                    units::shown(has.label()),
                ));
            }
        }
        acts.extend(keys.iter().map(|&key| Action::SetUnit(key, Some(unit.clone()))));
    }
    if let Some(to) = input.text("show_in") {
        for &key in &keys {
            let convert = if to.eq_ignore_ascii_case("file") {
                UnitConvert { enabled: false, pick: app.conversion_of(key).pick }
            } else {
                let from =
                    unit.as_ref().map_or_else(|| app.unit_of(key).into_owned(), |u| u.0.clone());
                if units::says_nothing(&from) {
                    return Err(format!("{} has no unit: give it one with \"unit\"", id_of(key)));
                }
                let pick: UnitPick = units::pick_for(&from, &to).ok_or_else(|| {
                    let others = match &units::choices_for(&from)[..] {
                        // Such as a temperature, which takes more than a factor.
                        [] => {
                            " here. A timeseries script can make a series in it: its result has a \
                               \"unit\" of its own"
                                .to_owned()
                        }
                        all => format!(", but to: {}", all.join(", ")),
                    };
                    let from = units::shown(from.label());
                    format!(
                        "{} is in {from}, which cannot be converted to {to}{others}",
                        id_of(key)
                    )
                })?;
                UnitConvert { enabled: true, pick }
            };
            acts.push(Action::SetConvert(key, convert));
        }
    }
    if let Some(name) = input.text("colour") {
        for &key in &keys {
            if app.coloured_by_script(key) {
                return Err(format!(
                    "The script of {} says itself which colours its highlights have: only another \
                     script, or a setting of this one, can change them",
                    id_of(key)
                ));
            }
            acts.push(Action::SetColour(key, colour_of(app, key, &name)?));
        }
    }
    if let Some(name) = input.text("colour_by_value") {
        let schemes = Scheme::ALL.map(|scheme| (scheme.label(), Some(scheme)));
        let all: Vec<(&str, Option<Scheme>)> =
            schemes.into_iter().chain([("none", None)]).collect();
        let scheme = listed(&name, &all)?;
        for &key in &keys {
            let now = app.colour_map(key);
            acts.push(Action::SetColourMap(
                key,
                match scheme {
                    Some(scheme) => ColourMap { scheme, in_plot: true, ..now },
                    None => ColourMap { in_plot: false, ..now },
                },
            ));
        }
    }
    let line = input.text("line");
    let line = line.map(|line| {
        listed(&line, &[("straight", Interp::Straight), ("staircase", Interp::Staircase)])
    });
    let marks = input.text("marks");
    let marks = marks.map(|marks| {
        listed(&marks, &[("auto", Marks::Auto), ("on", Marks::On), ("off", Marks::Off)])
    });
    let (line, marks) = (line.transpose()?, marks.transpose()?);
    if line.is_some() || marks.is_some() {
        for &key in &keys {
            let mut style = app.style(key);
            style.line = line.unwrap_or(style.line);
            style.marks = marks.unwrap_or(style.marks);
            acts.push(Action::SetStyle(key, style));
        }
    }
    let moved = ["shift", "offset", "scale"].map(|name| input.number(name));
    let [shift, offset, scale] = moved;
    let (shift, offset, scale) = (shift?, offset?, scale?);
    let reset = input.flag("reset") == Some(true);
    if reset || shift.is_some() || offset.is_some() || scale.is_some() {
        if scale == Some(0.0) {
            return Err("\"scale\" cannot be 0".to_owned());
        }
        for &key in &keys {
            let was = if reset { Transform::default() } else { app.transform(key) };
            acts.push(Action::SetTransform(
                key,
                Transform {
                    shift: shift.unwrap_or(was.shift),
                    offset: offset.unwrap_or(was.offset),
                    scale: scale.unwrap_or(was.scale),
                },
            ));
        }
    }
    acts.into_iter().for_each(|action| app.apply(action));
    let now = keys.iter().map(|&key| {
        let moved = app.transform(key);
        let mut out = json!({
            "id": id_of(key),
            "name": app.series_name(key).without_ai().text(),
            "unit": post::made::unit_text(&app.unit_of(key)),
        });
        if !moved.is_identity() {
            out["shift_offset_scale"] = json!([moved.shift, moved.offset, moved.scale]);
        }
        if let Some(shown) = read::shown_as(app, key) {
            out["user_sees"] = shown;
        }
        out
    });
    let now: Vec<Value> = now.collect();
    let mut out = json!({"series": now});
    if keys.iter().any(|&key| read::shown_as(app, key).is_some()) {
        out["note"] = json!(
            "Tools and scripts still have the values in \"unit\". Convert what you \
                             tell the user, by \"user_sees\""
        );
    }
    Ok(out.into())
}

// --- pages and tables ------------------------------------------------------------------------------

fn page(app: &mut App, input: &Input) -> Result<Step, String> {
    let does = input.need("do")?.to_ascii_lowercase();
    let tab = input.text("tab").map(|tab| tab_of(&tab)).transpose()?.unwrap_or(app.tab);
    if !matches!(tab, Tab::Analysis | Tab::Kpi) {
        return Err(
            "Only the analysis and the kpis tab have pages: say which with \"tab\"".to_owned()
        );
    }
    app.apply(Action::ShowTab(tab));
    let pages = |app: &App| match tab {
        Tab::Kpi => app.kpi.pages.clone(),
        _ => app.analysis.pages.clone(),
    };
    let which = match input.text("page").filter(|_| does != "add") {
        Some(page) => page_of(&pages(app), &page)?,
        None => pages(app).active().id,
    };
    let name = input.text("name");
    match does.as_str() {
        "add" => {
            act(app, Action::Page(Act::Add))?;
            if let Some(name) = name {
                let new = pages(app).active().id;
                act(app, Action::Page(Act::Rename(new, name)))?;
            }
        }
        "open" => act(app, Action::Page(Act::Open(which)))?,
        "close" => act(app, Action::Page(Act::Close(which)))?,
        "rename" => {
            let name = name.ok_or("\"name\" is missing")?;
            act(app, Action::Page(Act::Rename(which, name)))?;
        }
        "link" | "unlink" if tab == Tab::Kpi => return Err("Tables have no axes".to_owned()),
        "link" | "unlink" => act(app, Action::Page(Act::Link(which, does == "link")))?,
        other => return Err(format!("A page cannot be asked to {other}")),
    }
    let now = pages(app);
    let open = now.active().id;
    let all = now.all.iter().map(|page| json!({"name": page.name, "open": page.id == open}));
    Ok(json!({"tab": read::tab_name(tab), "pages": all.collect::<Vec<_>>()}).into())
}

fn table_view(app: &mut App, input: &Input) -> Result<Step, String> {
    let id = plot_of(app, &input.need("table")?)?;
    let item = app.kpi.pages.item(id).cloned().ok_or("That is no table of the kpis tab")?;
    let mut view = app.kpi.view(id);
    let table = app.kpi_table(&item, &view);
    let columns: Vec<Spoken> = table.columns.iter().map(|c| c.name.clone()).collect();
    let column = |name: &str| {
        let is = |c: &&Spoken| c.every().any(|c| c.eq_ignore_ascii_case(name));
        let found = columns.iter().find(is).map(|c| c.original().to_owned());
        let there = || columns.iter().map(Spoken::as_str).collect::<Vec<_>>().join(", ");
        found.ok_or_else(|| format!("There is no {name} in it: there are {}", there()))
    };
    if let Some(shown) = input.text("shown") {
        let all = [("table", Shown::Table), ("bars", Shown::Bars), ("donuts", Shown::Donuts)];
        view.shown = listed(&shown, &all)?;
    }
    if let Some(by) = input.text("by") {
        view.by = listed(&by, &[("row", By::Row), ("kpi", By::Kpi)])?;
    }
    let none = |text: &str| text.eq_ignore_ascii_case("none");
    if let Some(by) = input.text("sort_by") {
        view.sorted = match by.as_str() {
            by if none(by) => None,
            by if by.eq_ignore_ascii_case("label") => {
                Some(Sorted { by: table::Key::Label, down: false })
            }
            by => Some(Sorted { by: table::Key::Column(column(by)?), down: false }),
        };
    }
    if let (Some(down), Some(sorted)) = (input.flag("largest_first"), &mut view.sorted) {
        sorted.down = down;
    }
    let (row, by) = (input.text("relative_to_row"), input.text("relative_to_column"));
    if row.is_some() || by.is_some() {
        let row = match row.filter(|row| !none(row)) {
            Some(row) => {
                let row = result_of(app, &row)?;
                if !item.members.iter().any(|key| key.file == row) {
                    return Err("That is no row of this table".to_owned());
                }
                Some(row)
            }
            None => None,
        };
        let by = by.filter(|by| !none(by)).map(|by| column(&by)).transpose()?;
        view.relative = match (row, by) {
            (Some(row), Some(by)) => Some(Reference::Value(row, by)),
            (Some(row), None) => Some(Reference::Row(row)),
            (None, Some(by)) => Some(Reference::Column(by)),
            (None, None) => None,
        };
    }
    app.apply(Action::ShowTab(Tab::Kpi));
    let page = app.kpi.pages.page_of(id).map(|page| page.id);
    if let Some(page) = page {
        app.apply(Action::Page(Act::Open(page)));
    }
    app.apply(Action::SetView(id, view.clone()));
    let table = app.kpi_table(&item, &view);
    let rows = table.rows.iter().take(100).map(|row| {
        json!({"id": id_of(SeriesKey { file: row.id, series: SeriesId(0) }),
            "label": table::written(&row.label).without_ai().text(),
            "values": row.cells.iter().map(|v| v.map_or(Value::Null, super::value)).collect::<Vec<_>>()})
    });
    let rows: Vec<Value> = rows.collect();
    let columns: Vec<String> = table.columns.iter().map(table::Column::label).collect();
    Ok(json!({"table": plot_id(id), "columns": columns, "rows": rows}).into())
}

// --- files -----------------------------------------------------------------------------------------

/// A path as somebody writes it.
fn path_of(text: &str) -> PathBuf {
    let text = text.trim().trim_matches(['"', '\'']);
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    match (text.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(text),
    }
}

fn open_file(app: &mut App, input: &Input) -> Result<Step, String> {
    let path = path_of(&input.need("path")?);
    if !path.exists() {
        return Err(format!("There is no {}", path.display()));
    }
    if let Some(file) = input.text("decode") {
        let MadeOf::File(file) = source_of(app, &file)? else {
            return Err("\"decode\" has to be the id of a file, as 1".to_owned());
        };
        if !app.file(file).is_some_and(|f| f.has_can) {
            return Err("That file has no CAN frames".to_owned());
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let before = app.dataset(file).map_or(0, |ds| ds.series.len());
        app.apply(Action::ApplyDbc(file, name, DbcSource::Path(path)));
        return Ok(Step::Later(Later::new(move |app| {
            let Some(f) = app.file(file) else {
                return Some(Err("The file was closed".to_owned()));
            };
            if f.dbc_busy {
                return None;
            }
            let now = f.dataset.as_ref().map_or(0, |ds| ds.series.len());
            Some(match now > before {
                true => Ok(json!({"file": file.to_string(), "new_series": now - before}).into()),
                false => Err("It decodes none of the frames, or could not be read".to_owned()),
            })
        })));
    }
    let new: HashSet<FileId> = app.files.iter().map(|f| f.id).collect();
    let id = app.open(path);
    let new = !new.contains(&id);
    Ok(Step::Later(Later::new(move |app| {
        let Some(f) = app.file(id) else { return Some(Err("The file was closed".to_owned())) };
        match &f.status {
            Status::Opening => None,
            Status::Failed(why) => Some(Err(format!("It cannot be opened: {why}"))),
            Status::Loading | Status::Ready => {
                let series = f.dataset.as_ref().map_or(0, |ds| ds.series.len());
                let out =
                    json!({"id": id.to_string(), "name": f.name(), "series": series, "new": new});
                Some(Ok(Returned::from(out)))
            }
        }
    })))
}
