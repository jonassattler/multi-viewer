//! What is seen of post processing but for the rows of the tree: the menu of the scripts that take a
//! series, the menu of a result's settings, and the dialog of Options ▸ Post Processing.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{vec2, CornerRadius, Id, Rect, RichText, Sense, Ui, UiBuilder, Vec2};
use serde_json::{json, Value};
use tsmodel::SeriesId;

use super::browse::{self, Browse};
use super::derived::check_job;
use super::python::Stopper;
use super::source::{scripts_in, Source};
use super::{
    channel, channel_of, default_folder, default_python, said, Config, Failure, Hello, Kind,
    MadeOf, Order, PostSettings, Range, Registry, Script, ScriptKind, Setting,
};
use crate::ai::label;
use crate::app::{Action, App};
use crate::carbon::{self, Button, Hint, Icon, Severity, Size};
use crate::chrome;
use crate::files::{FileId, Pick, SeriesKey};
use crate::names::Name;
use crate::pixels::Pixels;
use crate::search::Pattern;
use crate::settings::Settings;
use crate::slider::{Hold, Moved, Slider};

/// Where things were drawn last frame: the self-test drives them through egui headless, and can
/// only click where something is.
#[derive(Clone, Debug, Default)]
pub struct Last {
    /// The settings icon of every result that has settings, and the × of every one.
    pub gears: Vec<(FileId, Rect)>,
    pub closes: Vec<(FileId, Rect)>,
    /// Where the name of every series in sight begins, and its colour.
    pub names: Vec<(SeriesKey, egui::Pos2, egui::Color32)>,
    /// The items of the menu of scripts while it is open, the scripts by their names; and what
    /// it says where it has no scripts to list.
    pub items: Vec<(String, Rect)>,
    pub says: Option<String>,
    /// The fields of the menu of settings while it is open, by the settings' names, and what the
    /// open list of one that names a series offers.
    pub fields: Vec<(String, Rect)>,
    pub options: Vec<(String, Rect)>,
    pub reset: Option<Rect>,
    /// The status line's Stop.
    pub stop: Option<Rect>,
    pub dialog: Option<Geom>,
    /// What can be added to the row of the tree that is selected, and the dialog that starts it.
    pub adds: Vec<(ScriptKind, Rect)>,
    pub derive: Option<super::derive::Geom>,
}

/// Where the dialog drew its widgets.
#[derive(Clone, Debug)]
pub struct Geom {
    pub python: Rect,
    pub folder: Rect,
    /// The scripts in the folder.
    pub list: browse::Drawn,
    /// What is seen of the one that is picked: its options or its text.
    pub pages: Vec<Rect>,
    /// Its options, by the names of its settings.
    pub options: Vec<(String, Rect)>,
    pub source: Rect,
    /// The toggle that says whether that is AI-generated.
    pub ai: Rect,
    pub discard: Rect,
    pub apply: Rect,
}

// --- the icons of a row --------------------------------------------------------------------

/// An icon button of a tree row, in the ink of what scripts of a kind make; on the ground of a
/// button whose menu is open while `open`.
fn row_button(
    ui: &Ui,
    rect: Rect,
    response: &egui::Response,
    (icon, kind): (Icon, ScriptKind),
    open: bool,
) {
    let t = carbon::of(ui);
    let ground = if response.is_pointer_button_down_on() {
        t.background_active
    } else if response.hovered() || open {
        t.background_hover
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, ground);
    let at = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    carbon::paint_icon(ui.painter(), at, icon, kind.colour(t));
}

/// A sentence in a menu, which would space its words to fill the line as it makes its items
/// fill it.
pub(super) fn sentence(ui: &mut Ui, text: &str) {
    ui.vertical(|ui| ui.label(text));
}

/// What opens the dialog of [`super::derive`], which has it as its heading, and what that is.
pub const START: &str = "Start Postprocessing";
pub const START_HINT: &str =
    "What the scripts can make of it, with their settings and an alias set first";

/// How wide the menu of scripts is at most where it says something at length.
const MENU_W: f32 = 320.0;
/// How tall its list of scripts is before it scrolls.
const LIST_H: f32 = 384.0;

/// Where a menu of scripts drew its items, and what it said where it has none.
pub struct ScriptMenu {
    pub items: Vec<(String, Rect)>,
    pub says: Option<String>,
}

/// What is above some entries of a menu: the scripts of a kind, in its colour and with its icon.
pub fn kind_heading(ui: &mut Ui, kind: ScriptKind) {
    let ink = kind.colour(carbon::of(ui));
    carbon::in_menu(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            carbon::paint_icon(ui.painter(), rect, kind.icon(), ink);
            ui.label(carbon::key(ui, kind.title()).color(ink));
        });
    });
}

/// What is said where there are no scripts for something: whether there are none at all, and
/// where they would have to be.
fn no_scripts(app: &App) -> String {
    if app.post.scripts().is_empty() {
        let folders = ScriptKind::ALL.map(ScriptKind::folder);
        let [first @ .., last] = &folders;
        format!("There are no scripts in {} or {last} of the folder yet.", first.join(", "))
    } else {
        "No script takes this: INPUT in a script says what it takes.".to_owned()
    }
}

/// The same where only those of a category are asked for.
pub(super) fn none_of(app: &App, only: Option<ScriptKind>) -> String {
    match only {
        Some(kind) if app.post.scripts().iter().all(|s| s.kind != kind) => {
            format!("There are no scripts in {} of the folder yet.", kind.folder())
        }
        _ => no_scripts(app),
    }
}

/// The box in a menu of scripts that has KPIs made of all that is like something, in the tests.
pub const TO_ALL: &str = "Add to All";

/// What that box says of `source`, and what it does; None if there is nothing like it.
pub(super) fn to_all(app: &App, source: MadeOf) -> Option<(String, String)> {
    let n = app.others_like(source).len();
    let of = match source {
        _ if n == 0 => return None,
        MadeOf::Series(_) => {
            let name = crate::text::quoted(app.plain_name(source));
            (format!("Add to All {} Called {name}", n + 1), "the series of that name in all files")
        }
        MadeOf::Group(..) => (format!("Add to All {} Groups Here", n + 1), "the groups beside it"),
        MadeOf::File(_) => (format!("Add to All {} Files", n + 1), "the other open files"),
    };
    Some((of.0, format!("Make the KPIs of {} too, with the same settings", of.1)))
}

/// The scripts, each of which makes something of `source`, or those of one category; and what is done
/// with them.
pub fn script_menu(
    ui: &mut Ui,
    app: &App,
    source: MadeOf,
    only: Option<ScriptKind>,
    acts: &mut Vec<Action>,
) -> ScriptMenu {
    ui.spacing_mut().item_spacing.y = 0.0;
    let registry = &app.post.registry;
    let mut scripts = app.scripts_for(source);
    scripts.retain(|s| only.is_none_or(|kind| s.kind == kind));
    // What KPIs are made of something can be made of what is like it, too.
    let (all, any) = (app.post.to_all, scripts.iter().any(|s| s.kind == ScriptKind::Kpi));
    let to_all = to_all(app, source);
    let mut items = Vec::new();
    let mut item = |ui: &mut Ui, text: &str| {
        let response = carbon::menu_item(ui, text);
        items.push((text.to_owned(), response.rect));
        response
    };
    let mut says = None;
    let mut say = |ui: &mut Ui, text: &str| {
        sentence(ui, text);
        says = Some(text.to_owned());
    };
    let heading = |ui: &mut Ui, text: &str| {
        carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, text)));
    };
    if only.is_none() {
        heading(ui, "Post Processing");
    }
    match registry {
        Registry::Unknown | Registry::Loading => carbon::in_menu(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(carbon::spinner(ui, 16.0));
                say(ui, "Reading the scripts…");
            });
        }),
        Registry::Failed(failure) => carbon::in_menu(ui, |ui| {
            ui.set_width(MENU_W);
            carbon::notification(ui, Severity::Error, |ui| say(ui, &failure.text));
        }),
        Registry::Loaded(_) if scripts.is_empty() => {
            carbon::in_menu(ui, |ui| {
                ui.set_max_width(MENU_W);
                say(ui, &none_of(app, only));
            });
            if item(ui, "Add Example Scripts")
                .hint(format!("Into {}", app.settings.post.folder().display()))
                .clicked()
            {
                acts.push(Action::AddExamples);
            }
        }
        Registry::Loaded(_) => {
            egui::ScrollArea::vertical().max_height(LIST_H).show(ui, |ui| {
                let mut listed = Scripts { app, source, all, items: &mut items, acts };
                for of_kind in scripts.chunk_by(|a, b| a.kind == b.kind) {
                    kind_heading(ui, of_kind[0].kind);
                    listed.show(ui, of_kind, 0);
                }
            });
        }
    }
    if let Some((text, hint)) = to_all.filter(|_| any) {
        carbon::menu_divider(ui);
        let mut to_all = all;
        let tick = carbon::in_menu(ui, |ui| carbon::checkbox(ui, &mut to_all, &text));
        items.push((TO_ALL.to_owned(), tick.rect));
        if tick.hint(hint).changed() {
            acts.push(Action::ToAll(to_all));
        }
    }
    carbon::menu_divider(ui);
    let mut item = |ui: &mut Ui, text: &str| {
        let response = carbon::menu_item(ui, text);
        items.push((text.to_owned(), response.rect));
        response
    };
    if item(ui, START).hint(START_HINT).clicked() {
        acts.push(Action::DeriveDialog(source, only));
        ui.close();
    }
    let reading = matches!(registry, Registry::Loading);
    if ui
        .add_enabled_ui(!reading, |ui| item(ui, "Reload Scripts"))
        .inner
        .hint("Read the scripts again, and make anew what the changed ones made")
        .clicked()
    {
        acts.push(Action::ReloadScripts);
    }
    if item(ui, "Restart Python")
        .hint(
            "For what was installed or changed outside the scripts folder. Everything is made anew",
        )
        .clicked()
    {
        acts.push(Action::RestartPython);
        ui.close();
    }
    if item(ui, "Open Scripts Folder")
        .hint(app.settings.post.folder().display().to_string())
        .clicked()
    {
        acts.push(Action::OpenScripts);
        ui.close();
    }
    if item(ui, "Python and Folder…")
        .hint("Options › Post Processing: which Python runs the scripts, and where they are")
        .clicked()
    {
        acts.push(Action::PostDialog);
        ui.close();
    }
    ScriptMenu { items, says }
}

/// The scripts of a menu, each of which makes something of `source`.
struct Scripts<'a> {
    app: &'a App,
    source: MadeOf,
    /// Whether KPIs are made of all that is like it.
    all: bool,
    items: &'a mut Vec<(String, Rect)>,
    acts: &'a mut Vec<Action>,
}

impl Scripts<'_> {
    /// Some of a kind, which are in the same folder down to `deep`: those in folders in that are in
    /// menus of these.
    fn show(&mut self, ui: &mut Ui, scripts: &[&Script], deep: usize) {
        for some in scripts.chunk_by(|a, b| a.folders().get(deep) == b.folders().get(deep)) {
            let Some(folder) = some[0].folders().get(deep).map(|f| (*f).to_owned()) else {
                some.iter().for_each(|s| self.script(ui, s));
                continue;
            };
            // Another kind may have a folder of that name.
            ui.push_id((some[0].kind, deep, folder.clone()), |ui| {
                let row = carbon::submenu(ui, folder.as_str(), None, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::ScrollArea::vertical()
                        .max_height(LIST_H)
                        .show(ui, |ui| self.show(ui, some, deep + 1));
                });
                self.items.push((folder, row.rect));
            });
        }
    }

    fn script(&mut self, ui: &mut Ui, s: &Script) {
        let item = |ui: &mut Ui| match &s.ai {
            Some(_) => carbon::menu_icon_item(ui, s.title.as_str(), |ui, at| {
                carbon::paint_ai_label(ui.painter(), carbon::of(ui), at, false);
            }),
            None => carbon::menu_item(ui, &s.title),
        };
        // Two can have one name, as a copy that is being changed.
        ui.push_id(&s.key, |ui| {
            let response = ui.add_enabled_ui(s.error.is_none(), item).inner;
            self.items.push((s.title.clone(), response.rect));
            if let Some(e) = &s.error {
                let file = super::file_of(&s.key);
                response.hint_disabled(format!("{file} cannot be used: {}", e.text));
                return;
            }
            let response = match (s.description.as_str(), &s.ai) {
                ("", None) => response,
                (text, None) => response.hint(text),
                (text, Some(_)) => response.hint(format!("{text}\nAn AI wrote this script").trim()),
            };
            if response.clicked() {
                self.acts.push(match (s.kind, self.all) {
                    (ScriptKind::Kpi, true) => {
                        let order = Order::new(self.source, &s.key);
                        Action::AddOrders(self.app.orders_for_all(&order))
                    }
                    _ => Action::AddResult(self.source, s.key.clone()),
                });
                ui.close();
            }
        });
    }
}

/// The settings icon of a result, and the menu of its script's settings it opens.
pub fn settings_button(ui: &mut Ui, app: &mut App, rect: Rect, id: FileId) {
    let response = ui.interact(rect, ui.scope_id().with(("post settings", id)), Sense::click());
    let mut open = app.post.open == Some(id);
    let kind = app.result(id).map_or(ScriptKind::TimeSeries, |d| d.kind);
    row_button(ui, rect, &response, (Icon::Settings, kind), open);
    app.post.last.gears.push((id, rect));
    let response = response.hint("The settings of the script that made it");
    carbon::field_menu(&response, &mut open, |ui| settings_menu(ui, app, id));
    if open {
        app.post.open = Some(id);
    } else if app.post.open == Some(id) {
        app.post.open = None;
    }
}

/// The × of a result.
pub fn remove_button(ui: &mut Ui, app: &mut App, rect: Rect, id: FileId) {
    app.post.last.closes.push((id, rect));
    let button = ui.scope_id().with(("remove result", id));
    let hint = "Remove it, and what was made from it";
    if chrome::close_button(ui, rect, button, hint).clicked() {
        app.act(Action::RemoveResult(id));
    }
}

/// The menu of settings: how wide its names and its fields are.
const NAME_W: f32 = 120.0;
pub(super) const FIELD_W: f32 = 160.0;
/// How wide a list of series is at least: their names are longer than most fields.
const CHANNELS_W: f32 = 280.0;

/// The times that a script on `source` is given, and what they were set to, if they were: all there
/// are, or some, for which there is a slider under the list and a field for either end. Where all of
/// that is goes into `fields`.
pub fn range_field(
    ui: &mut Ui,
    app: &App,
    salt: impl Hash + Debug + Copy,
    source: MadeOf,
    now: Range,
    fields: &mut Vec<(String, Rect)>,
) -> Option<Range> {
    let whole = app.extent_of(source);
    let shown = whole.map(|whole| seen_of(whole, app.window_of(source)));
    let mut picked = now;
    ui.horizontal(|ui| {
        field_name(ui, "Range");
        let field = carbon::Dropdown::new(("post range", salt), now.label()).width(FIELD_W);
        let response = field.show(ui, |ui| {
            // It begins with what the plots show, from where it is set.
            let own = match now {
                Range::Times(_) => Some(now),
                _ => shown.map(Range::Times),
            };
            for range in [Some(Range::Whole), Some(Range::Window), own].into_iter().flatten() {
                carbon::option(ui, &mut picked, range, range.label());
            }
        });
        let hint =
            "All of the series; only the times the plots of the Time Series tab show, and it \
                    is made again whenever those are others; or the times that you set here";
        fields.push(("range".to_owned(), response.hint(hint).rect));
    });
    if picked != now {
        return Some(picked);
    }
    let times = match now {
        Range::Whole => None,
        Range::Window => shown,
        Range::Times(times) => Some(times),
    };
    let set = times_field(ui, app, ("post times", salt), whole?, times?, fields);
    carbon::helper(
        ui,
        match now {
            Range::Window => "Follows the plots. Move an end to keep a range.",
            _ => "Stays as it is, whatever the plots show.",
        },
    );
    set.map(Range::Times)
}

/// What of `whole` is seen, which is all of it if nothing is.
fn seen_of([e0, e1]: [f64; 2], shown: Option<[f64; 2]>) -> [f64; 2] {
    let [a, b] = shown.map_or([e0, e1], |[a, b]| [a.max(e0), b.min(e1)]);
    if a < b {
        [a, b]
    } else {
        [e0, e1]
    }
}

/// What is being set of some times, from frame to frame: they are only taken once the button is let
/// go, as something is made of them then.
#[derive(Clone, Copy, Default)]
struct Picking {
    hold: Option<Hold>,
    times: Option<[f64; 2]>,
}

/// Some times out of all there are, on a slider and in a field for either end; what they were set to.
fn times_field(
    ui: &mut Ui,
    app: &App,
    salt: impl Hash + Debug,
    whole: [f64; 2],
    now: [f64; 2],
    fields: &mut Vec<(String, Rect)>,
) -> Option<[f64; 2]> {
    const TO: f32 = 32.0;
    let id = Id::unique(salt);
    let mut set = ui.data(|d| d.get_temp::<Picking>(id)).unwrap_or_default();
    let width = NAME_W + 8.0 + FIELD_W;
    let step = step_of(whole, width);

    let (track, _) = ui.allocate_exact_size(vec2(width, crate::pane::TRACK_H), Sense::hover());
    let slider = Slider::new(Pixels::of(ui), track, false, whole);
    let is = set.times.unwrap_or(now);
    let (slid, moved) = slider.interact(ui, id, is, &mut set.hold, &app.settings.controls);
    if let Some((moved, to)) = moved {
        set.times = Some(on_steps(moved, to, whole, step));
    }
    let is = set.times.unwrap_or(now);
    let t = carbon::of(ui);
    slider.paint_ground(ui);
    slider.paint(ui, is, [], t.highlight, t.interactive);
    fields.push(("range slider".to_owned(), slider.track));
    let mut held = slid.dragged();
    slid.hint(
        "Drag the edges, or what is between them; the wheel makes it longer or shorter; double \
         click: all of it",
    );

    let only_seconds = app.settings.only_seconds;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let size = vec2((width - TO) / 2.0, 24.0);
        for (n, name) in ["range from", "range to"].into_iter().enumerate() {
            if n == 1 {
                let (rect, _) = ui.allocate_exact_size(vec2(TO, size.y), Sense::hover());
                let (at, font) = (egui::Align2::CENTER_CENTER, carbon::sans(carbon::BODY));
                ui.painter().text(rect.center(), at, "to", font, t.text_secondary);
            }
            let mut value = is[n];
            let field = egui::DragValue::new(&mut value)
                .speed(step)
                .update_while_editing(false)
                .custom_formatter(|v, _| crate::text::time(v, only_seconds))
                .custom_parser(crate::text::seconds);
            let field = carbon::number_field(ui, size, field);
            held |= field.dragged();
            if value != is[n] {
                // One cannot go past the other.
                let least = step.min(whole[1] - whole[0]);
                set.times = Some(match n {
                    0 => [value.clamp(whole[0], (is[1] - least).max(whole[0])), is[1]],
                    _ => [is[0], value.clamp((is[0] + least).min(whole[1]), whole[1])],
                });
            }
            fields.push((name.to_owned(), field.rect));
        }
    });

    let done = set.times.filter(|_| !held);
    if done.is_some() {
        set.times = None;
    }
    ui.data_mut(|d| d.insert_temp(id, set));
    done.filter(|times| *times != now)
}

/// What the times that are set with a slider `width` wide are multiples of: a round number that is no
/// more than a point of it.
fn step_of([e0, e1]: [f64; 2], width: f32) -> f64 {
    10f64.powf(((e1 - e0) / f64::from(width)).log10().floor())
}

/// Times that a slider has them at, on the next steps, but for the ends of all there is.
fn on_steps(moved: Moved, [a, b]: [f64; 2], [e0, e1]: [f64; 2], step: f64) -> [f64; 2] {
    let near = |t: f64| {
        // Written with its decimals, or there would be some that nobody set.
        let decimals = (-step.log10()).round().max(0.0) as usize;
        let on = (t / step).round() * step;
        format!("{on:.decimals$}").parse::<f64>().unwrap_or(on).clamp(e0, e1)
    };
    let least = step.min(e1 - e0);
    let at_end = |t: f64, end: f64| (t - end).abs() < step / 2.0;
    let start = if at_end(a, e0) { e0 } else { near(a) };
    let end = if at_end(b, e1) { e1 } else { near(b) };
    match moved {
        Moved::Start => [start.min(b - least).max(e0), b],
        Moved::End => [a, end.max(a + least).min(e1)],
        Moved::Both if end - start < least => [a, b],
        Moved::Both => [start, end],
    }
}

fn settings_menu(ui: &mut Ui, app: &mut App, id: FileId) {
    let mut acts = Vec::new();
    let drawn = settings_fields(ui, app, id, &mut acts);
    let last = &mut app.post.last;
    (last.fields, last.options, last.reset) = (drawn.fields, drawn.options, drawn.reset);
    for act in acts {
        app.act(act);
    }
}

/// Where the settings of a result were drawn.
#[derive(Default)]
pub struct SettingsRects {
    pub fields: Vec<(String, Rect)>,
    pub options: Vec<(String, Rect)>,
    pub reset: Option<Rect>,
}

/// What there is to set of a result, for the menu of its icon and that of its row in a table.
pub fn settings_fields(
    ui: &mut Ui,
    app: &App,
    id: FileId,
    acts: &mut Vec<Action>,
) -> SettingsRects {
    let Some(d) = app.result(id) else { return SettingsRects::default() };
    let (source, range) = (d.source, d.range);
    let limited = app.can_be_limited(d.kind, source);
    let (set, failure) = (d.settings.clone(), d.failure.clone().filter(|_| !d.busy()));
    let name = d.name.clone();
    let settings = app.post.script(&d.script).map(|s| s.settings.clone()).unwrap_or_default();
    let mut fields = Vec::new();
    let mut options = Vec::new();
    let mut done = None;
    carbon::in_menu(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        ui.set_width(NAME_W + 8.0 + FIELD_W);
        ui.label(RichText::new(name).font(carbon::semibold(carbon::BODY)));
        for s in &settings {
            let now = set.get(&s.name).unwrap_or(&s.default);
            let (rect, new) = field(ui, app, id, Some(source), s, now, &mut options);
            fields.push((s.name.clone(), rect));
            if let Some(value) = new {
                acts.push(Action::SetResult(id, Some((s.name.clone(), value))));
            }
        }
        if limited {
            if let Some(range) = range_field(ui, app, id, source, range, &mut fields) {
                acts.push(Action::SetRange(id, range));
            }
        }
        if let Some(failure) = &failure {
            ui.add_space(4.0);
            carbon::notification(ui, Severity::Error, |ui| sentence(ui, &failure.text));
        }
        ui.add_space(4.0);
        let reset = Button::ghost("Reset to Defaults").size(Size::Xs);
        let reset = ui.add_enabled(!set.is_empty(), reset);
        done = Some(reset.rect);
        if reset.clicked() {
            acts.push(Action::SetResult(id, None));
        }
    });
    SettingsRects { fields, options, reset: done }
}

/// Over what is said of the running script: all that Python is still to make.
pub fn queue_popover(over: egui::Response, app: &App) {
    let queue = app.queue();
    if queue.is_empty() {
        return;
    }
    over.hint_ui(|ui| {
        ui.label(carbon::key(ui, "Post Processing"));
        for d in queue.iter().take(QUEUE_MOST) {
            let ink = d.kind.colour(carbon::of(ui));
            let source = app.plain_name(d.source);
            let doing = app.post.doing().filter(|_| d.runs()).map(|d| d.says());
            let doing = doing.unwrap_or_else(|| "waits".to_owned());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                carbon::paint_icon(ui.painter(), rect, d.kind.icon(), ink);
                ui.label(RichText::new(d.label()).color(ink));
                ui.label(format!("on {source}"));
                ui.label(RichText::new(doing).color(carbon::of(ui).text_secondary));
            });
        }
        if queue.len() > QUEUE_MOST {
            ui.label(format!("and {} more", queue.len() - QUEUE_MOST));
        }
    });
}

/// How many results the popover of the queue lists.
const QUEUE_MOST: usize = 12;

/// What a number changes by for each point it is dragged: a hundredth of what it is, or of its
/// default where that is more, so that it gets to zero and past it.
fn drag_speed(now: &Value, default: &Value) -> f64 {
    let size = |v: &Value| v.as_f64().unwrap_or_default().abs();
    let usual = if size(default) == 0.0 { 1.0 } else { size(default) };
    size(now).max(usual) * 0.01
}

/// What a field is of, before it.
pub(super) fn field_name(ui: &mut Ui, name: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(NAME_W, 24.0), Sense::hover());
    let ink = carbon::of(ui).text_secondary;
    let font = carbon::sans(carbon::BODY);
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(NAME_W);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let at = egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
}

/// The series of a file a list offers, and what it was made for.
#[derive(Clone)]
struct Offered {
    of: (MadeOf, u64, u64, String),
    series: Arc<Vec<SeriesId>>,
}

/// The field of a setting that names a series of the file `source` is from, and the list it
/// opens: searched by typing.
fn channel_field(
    ui: &mut Ui,
    app: &App,
    salt: impl Hash + Debug,
    source: MadeOf,
    now: &Value,
    options: &mut Vec<(String, Rect)>,
) -> (Rect, Option<Value>) {
    let root = app.root_of(source);
    let (file, own) = (root.file(), root.series().map(|key| key.series));
    let of = |id: SeriesId| SeriesKey { file, series: id };
    let id = Id::unique(("post channel", salt));
    let was = channel_of(now);
    let font = carbon::sans(carbon::BODY);
    let set = |name: Name| name.job(&font, egui::Color32::PLACEHOLDER);
    let shown = was.map_or_else(|| Name::plain("Pick a series"), |s| app.series_name(of(s)));
    let mut picked = was;
    let mut open = false;
    let field = carbon::Dropdown::new(id, set(shown.clone())).width(FIELD_W);
    let field = field.show(ui, |ui| {
        open = true;
        ui.set_min_width(CHANNELS_W);
        let kept = ui.data(|d| d.get_temp::<String>(id));
        let mut query = kept.clone().unwrap_or_default();
        let search = carbon::search(ui, &mut query, "post channel query", "Search series", 32.0);
        if kept.is_none() {
            // It has just been opened, to be typed in at once.
            search.request_focus();
        }
        let of_list = (root, app.generation, app.aliases.changes(), query.clone());
        ui.data_mut(|d| d.insert_temp(id, query));
        let before = ui.data(|d| d.get_temp::<Offered>(id)).filter(|o| o.of == of_list);
        let list = before.map(|o| o.series).unwrap_or_else(|| {
            let pattern = Pattern::new(&of_list.3, false);
            let all = app.dataset(file).into_iter().flat_map(|ds| &ds.series);
            let found = all.filter(|s| {
                Some(s.id) != own
                    && s.dtype.is_plottable()
                    && (pattern.is_empty() || app.finds(&pattern, of(s.id), &s.name))
            });
            let series = Arc::new(found.map(|s| s.id).collect::<Vec<_>>());
            ui.data_mut(|d| d.insert_temp(id, Offered { of: of_list, series: series.clone() }));
            series
        });
        if list.is_empty() {
            carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, "No series is called that")));
        }
        carbon::long_list(ui, list.len(), |ui, k| {
            let name = app.series_name(of(list[k]));
            let said = name.to_string();
            let option = carbon::option(ui, &mut picked, Some(list[k]), set(name));
            options.push((said, option.rect));
        });
    });
    if !open {
        ui.data_mut(|d| {
            d.remove::<String>(id);
            d.remove::<Offered>(id);
        });
    }
    let rect = field.rect;
    if was.is_some() {
        field.hint(shown);
    }
    let new =
        picked.filter(|_| picked != was).and_then(|id| Some(channel(id, &app.info(of(id))?.name)));
    (rect, new)
}

/// A setting: its name and its field, of the kind its default says, for a script on `source`, or
/// only to be seen where there is none. Where the field is, and what it was set to, if it was. What an open list of series offers goes
/// into `options`.
pub fn field(
    ui: &mut Ui,
    app: &App,
    id: impl Hash + Debug + Copy,
    source: Option<MadeOf>,
    s: &Setting,
    now: &Value,
    options: &mut Vec<(String, Rect)>,
) -> (Rect, Option<Value>) {
    let size = vec2(FIELD_W, 24.0);
    ui.horizontal(|ui| {
        field_name(ui, &s.title());
        // While a number is written, or dragged, the pointer is off its field.
        let number = |ui: &mut Ui, value: egui::DragValue<'_>| {
            carbon::number_field(ui, size, value.update_while_editing(false)).rect
        };
        match &s.kind {
            Kind::Channel(like) => match source {
                Some(source) => channel_field(ui, app, (id, &s.name), source, now, options),
                // What it is depends on the file. It is looked for by this.
                None => {
                    let like = format!("Like {}", crate::text::quoted(like.clone()));
                    let field = carbon::Dropdown::new(("post channel of none", id, &s.name), like);
                    (field.width(FIELD_W).show(ui, |_| {}).rect, None)
                }
            },
            Kind::Bool => {
                let mut on = now.as_bool().unwrap_or_default();
                let response = carbon::checkbox(ui, &mut on, "");
                (response.rect, response.changed().then(|| json!(on)))
            }
            Kind::Int => {
                let before = now.as_i64().unwrap_or_default();
                let mut n = before;
                let speed = drag_speed(now, &s.default).max(0.1);
                let rect = number(ui, egui::DragValue::new(&mut n).speed(speed));
                (rect, (n != before).then(|| json!(n)))
            }
            Kind::Float => {
                let before = now.as_f64().unwrap_or_default();
                let mut x = before;
                let speed = drag_speed(now, &s.default);
                let rect = number(ui, egui::DragValue::new(&mut x).speed(speed).max_decimals(9));
                (rect, (x != before && x.is_finite()).then(|| json!(x)))
            }
            Kind::Text => {
                // Kept apart while it is written: the script is run once that is done.
                let edit = Id::unique(("post text", id, &s.name));
                let mut text = ui.data(|d| d.get_temp::<String>(edit)).unwrap_or_else(|| said(now));
                let response = carbon::text_field(ui, &mut text, edit, "", size);
                let done = response.lost_focus();
                if response.has_focus() {
                    ui.data_mut(|d| d.insert_temp(edit, text.clone()));
                } else {
                    ui.data_mut(|d| d.remove::<String>(edit));
                }
                (response.rect, (done && said(now) != text).then(|| json!(text)))
            }
            Kind::Choice(choices) => {
                let before = said(now);
                let mut picked = before.clone();
                let field = carbon::Dropdown::new(("post choice", id, &s.name), before.clone());
                let response = field.width(FIELD_W).show(ui, |ui| {
                    for c in choices {
                        carbon::option(ui, &mut picked, c.clone(), c.as_str());
                    }
                });
                (response.rect, (picked != before).then(|| json!(picked)))
            }
        }
    })
    .inner
}

// --- the dialog ------------------------------------------------------------------------------

/// The dialog of Options ▸ Post Processing while it is open: what is written in it, none of
/// it in force until it is applied, and which Python that names.
pub struct Draft {
    pub python: String,
    pub folder: String,
    /// The Python last asked what it is, and what it said.
    asked: Option<String>,
    pub answer: Option<Result<Hello, Failure>>,
    stopper: Stopper,
    /// The folder whose scripts are listed, and its scripts by their files alone, or why there are
    /// none to list.
    listed: Option<PathBuf>,
    scripts: Result<Vec<Script>, String>,
    /// The list of them, and what is seen of the one that is picked, with its text.
    pub browse: Browse,
    pub page: Page,
    pub source: Source,
    /// The scripts that are to say of themselves that they are AI-generated, or not any more, and
    /// how they are then.
    relabelled: BTreeMap<String, (bool, Source)>,
}

/// What is seen of the script that is picked in the dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    /// What there is to set of it.
    #[default]
    Options,
    /// Its text, and whether an AI wrote that.
    Script,
}

impl Drop for Draft {
    fn drop(&mut self) {
        // Something that is no Python may never answer.
        self.stopper.stop();
    }
}

impl Draft {
    pub fn new(s: &PostSettings) -> Draft {
        Draft {
            python: s.python.clone(),
            folder: s.folder.clone(),
            asked: None,
            answer: None,
            stopper: Stopper::default(),
            listed: None,
            scripts: Ok(Vec::new()),
            browse: Browse::new(&[]),
            page: Page::default(),
            source: Source::default(),
            relabelled: BTreeMap::new(),
        }
    }

    /// With the text of a script shown, to be reviewed.
    pub fn of_script(s: &PostSettings, key: &str) -> Draft {
        let mut draft = Draft::new(s);
        draft.page = Page::Script;
        draft.browse.pick(key);
        draft
    }

    /// The file of the script that is picked, in the folder; empty if none is.
    pub fn script(&self) -> String {
        self.browse.picked.as_deref().map(super::file_of).unwrap_or_default()
    }

    /// Whether the script that is shown is AI-generated: what it is to say of itself, or does.
    pub fn is_ai(&self) -> bool {
        match self.relabelled.get(&self.script()) {
            Some((ai, _)) => *ai,
            None => self.source.text().is_ok_and(|text| label::written_by(text).is_some()),
        }
    }

    /// Have it say so once this is applied, or not say so.
    pub fn set_ai(&mut self, ai: bool) {
        let Ok(text) = self.source.text() else { return };
        if label::written_by(text).is_some() == ai {
            self.relabelled.remove(&self.script());
        } else {
            let text = Source::of_text(relabelled(text, ai));
            self.relabelled.insert(self.script(), (ai, text));
        }
    }

    /// Write that into the scripts. What could not be written is said.
    fn relabel(&self) -> Result<(), String> {
        let folder = self.settings().folder();
        for (script, (ai, _)) in &self.relabelled {
            let path = folder.join(script);
            // As it is now: it may have been written to since it was shown.
            let done = std::fs::read(&path).and_then(|bytes| {
                let text = String::from_utf8(bytes).map_err(std::io::Error::other)?;
                if label::written_by(&text).is_some() == *ai {
                    return Ok(());
                }
                crate::files::replace(&path, relabelled(&text, *ai).as_bytes())
            });
            done.map_err(|e| format!("{} cannot be labelled: {e}", path.display()))?;
        }
        Ok(())
    }

    /// List the scripts of the folder that is named, if it is another than the one listed.
    fn look(&mut self) {
        let folder = self.settings().folder();
        if self.listed.as_ref() == Some(&folder) {
            return;
        }
        self.scripts = match scripts_in(&folder) {
            Ok(files) if files.is_empty() => Err("There are no scripts in this folder.".to_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err("There is no such folder yet.".to_owned())
            }
            Ok(files) => Ok(files.iter().filter_map(|file| Script::of_file(file)).collect()),
            Err(e) => Err(format!("The folder cannot be read: {e}")),
        };
        self.listed = Some(folder);
    }

    /// Whether the scripts that are listed are those that are in force.
    fn is_in_force(&self, app: &App) -> bool {
        self.listed.as_ref() == Some(&app.settings.post.folder())
    }

    fn settings(&self) -> PostSettings {
        PostSettings {
            python: self.python.trim().to_owned(),
            folder: self.folder.trim().to_owned(),
        }
    }

    /// Which Python `python` names.
    pub fn checked(&mut self, python: &str, answer: Result<Hello, Failure>) {
        if self.asked.as_deref() == Some(python) {
            self.answer = Some(answer);
        }
    }

    /// A file or a folder was picked for it.
    pub fn picked(&mut self, what: Pick, path: &Path) {
        let path = path.display().to_string();
        match what {
            Pick::Scripts => self.folder = path,
            _ => self.python = path,
        }
    }

    /// Where the system's dialog starts to look.
    pub fn start(&self, what: Pick) -> Option<PathBuf> {
        let settings = self.settings();
        match what {
            Pick::Scripts => Some(settings.folder()).filter(|p| p.is_dir()),
            _ => Path::new(&settings.python).parent().filter(|p| p.is_dir()).map(Path::to_path_buf),
        }
    }
}

/// A script that says it is AI-generated, or does not.
fn relabelled(text: &str, ai: bool) -> String {
    match ai {
        true => label::marked(text, &format!("an AI, {}", crate::ai::today())),
        false => label::checked(text),
    }
}

const MODAL_W: f32 = 720.0;
/// The two buttons beside each field.
const BUTTON_W: f32 = 120.0;
/// The scripts, and what is seen of the one that is picked: how tall at the least and at the most,
/// and how much of the window's height the rest of the dialog needs.
const BODY_H: std::ops::RangeInclusive<f32> = 160.0..=400.0;
const REST_H: f32 = 480.0;
/// Of that, what is said of the folder: only in a window that is at least so tall.
const WHAT_H: f32 = 44.0;
const ROOMY: f32 = 720.0;

/// Options ▸ Post Processing, if it is open: a dialog over everything else.
pub fn dialog(ctx: &egui::Context, app: &mut App) {
    app.post.last.dialog = None;
    let Some(mut draft) = app.post.draft.take() else { return };
    let mut answer = None;
    let mut writing = false;
    let mut geom = Geom {
        python: Rect::NOTHING,
        folder: Rect::NOTHING,
        list: browse::Drawn::default(),
        pages: Vec::new(),
        options: Vec::new(),
        source: Rect::NOTHING,
        ai: Rect::NOTHING,
        discard: Rect::NOTHING,
        apply: Rect::NOTHING,
    };
    let width = MODAL_W.min(ctx.content_rect().width() - 32.0);
    let modal = carbon::modal(ctx, "post processing", width, |ui| {
        carbon::modal_body(ui, "Post Processing", |ui| {
            let field_w = ui.available_width() - 2.0 * (BUTTON_W + 1.0);
            let line = |ui: &mut Ui, text: &mut String, id: &str, hint: &str, names: [&str; 2]| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    let field = carbon::text_field(ui, text, id, hint, vec2(field_w, 32.0));
                    let buttons =
                        names.map(|n| ui.add(Button::secondary(n).width(BUTTON_W)).clicked());
                    (field, buttons)
                })
                .inner
            };
            ui.label(carbon::key(ui, "Python"));
            let names = ["Interpreter…", "Environment…"];
            let (field, [interpreter, environment]) =
                line(ui, &mut draft.python, "post python", default_python(), names);
            writing = field.has_focus();
            geom.python = field.rect;
            field.hint(
                "An interpreter, the folder of an environment (venv, uv, conda), or the name of \
                 one on the PATH",
            );
            if interpreter {
                app.act(Action::PickPost(Pick::Interpreter));
            }
            if environment {
                app.act(Action::PickPost(Pick::Environment));
            }
            says_python(ui, draft.answer.as_ref());

            ui.add_space(8.0);
            ui.label(carbon::key(ui, "Scripts Folder"));
            let usual = default_folder().display().to_string();
            let (field, [choose, show]) =
                line(ui, &mut draft.folder, "post folder", &usual, ["Choose…", "Open"]);
            geom.folder = field.rect;
            let naming = field.has_focus();
            if choose {
                app.act(Action::PickPost(Pick::Scripts));
            }
            if show {
                if let Err(e) = super::open_folder(&draft.settings().folder()) {
                    app.notify(e, true);
                }
            }
            let what =
                "Every Python file in its folders timeseries, analysis, highlights and kpi, \
                        and in the folders in those, is a script, except those whose name begins \
                        with _.";
            // In a low window the scripts need the room.
            let window = ui.ctx().content_rect().height();
            let roomy = window >= ROOMY;
            match roomy {
                true => drop(carbon::helper(ui, what)),
                false => drop(field.hint(what)),
            }

            // Once a folder is written: what is in it.
            if !naming {
                draft.look();
            }
            ui.add_space(8.0);
            ui.label(carbon::key(ui, "Scripts in This Folder"));
            let height = window - if roomy { REST_H } else { REST_H - WHAT_H };
            let height = height.clamp(*BODY_H.start(), *BODY_H.end());
            scripts(ui, app, &mut draft, height, &mut geom);
        });
        let [discard, apply] = carbon::modal_buttons(ui, width, "Discard", "Apply");
        if discard.clicked() {
            answer = Some(false);
        }
        if apply.clicked() {
            answer = Some(true);
        }
        (geom.discard, geom.apply) = (discard.rect, apply.rect);
    });
    if answer.is_none() && carbon::left(&modal) {
        answer = Some(false);
    }
    app.post.last.dialog = Some(geom);
    match answer {
        Some(true) => {
            if let Err(e) = draft.relabel() {
                app.notify(e, true);
            }
            app.set_settings(Settings { post: draft.settings(), ..app.settings.clone() });
        }
        Some(false) => {}
        None => {
            // Once a name is written: which Python is it?
            let config: Config = draft.settings().config(PathBuf::new());
            if !writing && draft.asked.as_ref() != Some(&config.python) {
                draft.stopper.stop();
                draft.stopper = Stopper::default();
                draft.asked = Some(config.python.clone());
                draft.answer = None;
                check_job(&app.jobs, config, draft.stopper.clone());
            }
            app.post.draft = Some(draft);
        }
    }
}

/// The scripts of the folder with the search over them, and what there is to see of the one that is
/// picked: all in so much height.
fn scripts(ui: &mut Ui, app: &App, draft: &mut Draft, height: f32, geom: &mut Geom) {
    let in_force = draft.is_in_force(app);
    let files = match &draft.scripts {
        Ok(files) => files.clone(),
        Err(why) => {
            carbon::helper(ui, why);
            return;
        }
    };
    // What Python said of them, or their names alone.
    let known = |file: &Script| app.post.script(&file.key).filter(|_| in_force);
    let all: Vec<&Script> = files.iter().map(|file| known(file).unwrap_or(file)).collect();
    draft.browse.head(ui, &all, &mut geom.list);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let left = rect.with_max_x(rect.left() + browse::LIST_W);
    let inside = |rect: Rect, id: &str| UiBuilder::new().max_rect(rect).id_salt(id.to_owned());
    let mut list = ui.new_child(inside(left, "scripts"));
    draft.browse.list(&mut list, &all, &mut geom.list);

    let right = rect.with_min_x(left.right() + 24.0);
    let mut ui = ui.new_child(inside(right, "script"));
    let ui = &mut ui;
    ui.set_clip_rect(right.expand(4.0).intersect(ui.clip_rect()));
    let picked = draft.browse.picked.clone();
    let Some(script) = picked.and_then(|key| all.iter().find(|s| s.key == key).copied()) else {
        return;
    };
    ui.spacing_mut().item_spacing.y = 8.0;
    let pages = [(Page::Options, "Options"), (Page::Script, "Script")];
    geom.pages = carbon::tabs(ui, &mut draft.page, &pages);
    match draft.page {
        Page::Options => options(ui, app, script, in_force, geom),
        Page::Script => {
            let path = draft.settings().folder().join(draft.script());
            draft.source.read(&path, 0);
            text(ui, draft, geom);
        }
    }
}

/// What a script does, and what there is to set of it: to be seen and not to be set, as that is done
/// for each series.
fn options(ui: &mut Ui, app: &App, s: &Script, in_force: bool, geom: &mut Geom) {
    let area = egui::ScrollArea::vertical().auto_shrink(false).id_salt("options of a script");
    area.show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        if !super::derive::about(ui, s) {
            return;
        }
        ui.add_space(4.0);
        match &app.post.registry {
            _ if !in_force => {
                let text = "What it does and its options are shown once this folder is applied.";
                carbon::helper(ui, text);
                return;
            }
            Registry::Loaded(_) if app.post.script(&s.key).is_some() => {}
            Registry::Loaded(_) => {
                carbon::helper(ui, "It is new: its options are shown once it is read.");
                return;
            }
            Registry::Unknown | Registry::Loading => {
                ui.horizontal(|ui| {
                    ui.add(carbon::spinner(ui, 16.0));
                    ui.label("Reading the scripts…");
                });
                return;
            }
            Registry::Failed(_) => {
                let text = "What it does and its options are not known: Python cannot read it.";
                carbon::helper(ui, text);
                return;
            }
        }
        carbon::helper(ui, format!("Set for each series, with {START} in its menu."));
        ui.add_space(4.0);
        ui.add_enabled_ui(false, |ui| {
            for setting in &s.settings {
                let id = ("post options", &s.key);
                let (rect, _) =
                    field(ui, app, id, None, setting, &setting.default, &mut Vec::new());
                geom.options.push((setting.name.clone(), rect));
            }
            if matches!(s.kind, ScriptKind::Analysis | ScriptKind::Kpi)
                && s.input != super::Input::Analysis
            {
                ui.horizontal(|ui| {
                    field_name(ui, "Range");
                    let whole = Range::Whole.label();
                    let field = carbon::Dropdown::new("post range of none", whole).width(FIELD_W);
                    geom.options.push(("range".to_owned(), field.show(ui, |_| {}).rect));
                });
            }
            let alias = super::derive::alias_field(ui, &mut String::new());
            geom.options.push(("alias".to_owned(), alias));
        });
    });
}

/// The text of the script that is picked, and whether an AI wrote it.
fn text(ui: &mut Ui, draft: &mut Draft, geom: &mut Geom) {
    // The toggle, and what is said of it: in a low window the script needs that room.
    let roomy = ui.ctx().content_rect().height() >= ROOMY;
    let below = if roomy { 100.0 } else { 60.0 };
    let height = (ui.available_height() - below).max(48.0);
    let script = draft.script();
    let source = draft.relabelled.get(&script).map_or(&draft.source, |(_, text)| text);
    let mut ai = draft.is_ai();
    let before = ai;
    // At the upper right, where Carbon has the label of a field, beside the scroll bar.
    const LABEL: f32 = carbon::AI_XS;
    let room = ai.then_some(LABEL as i8 + 8);
    let shown = source.show_of(ui, "post source", height, false, room);
    geom.source = shown.rect;
    if ai {
        let by = source.text().ok().and_then(label::written_by);
        let corner = shown.rect.right_top() + Vec2::new(-16.0 - LABEL, 8.0);
        let at = Rect::from_min_size(corner, Vec2::splat(LABEL));
        carbon::ai_label_at(ui, at, ui.scope_id().with("post source label"), |ui| {
            let what = format!("\"{script}\" was written by an AI.");
            label::explain(ui, &what, &by.unwrap_or_default());
        });
    }
    let readable = draft.source.text().is_ok();
    let toggle = |ui: &mut Ui| carbon::toggle_field(ui, &mut ai, "AI-Generated", ["No", "Yes"]);
    let toggled = ui.add_enabled_ui(readable, toggle).inner;
    geom.ai = toggled.rect;
    let says = match before {
        true => "Switch this off once you have checked the script: what it makes loses its AI label then.",
        false => "Switch this on if an AI wrote the script: what it makes gets an AI label then.",
    };
    if roomy {
        carbon::helper(ui, says);
    } else {
        toggled.hint(says);
    }
    if ai != before {
        draft.set_ai(ai);
    }
}

/// What the Python that is named said of itself, or why it cannot be used.
fn says_python(ui: &mut Ui, answer: Option<&Result<Hello, Failure>>) {
    let t = carbon::of(ui);
    let small = |text: String| RichText::new(text).size(carbon::LABEL);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let Some(answer) = answer else {
            ui.add(carbon::spinner(ui, 16.0));
            ui.label(small("Starting Python…".into()).color(t.text_secondary));
            return;
        };
        let severity = if answer.is_ok() { Severity::Success } else { Severity::Error };
        let (colour, icon, inner) = severity.look(t);
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        carbon::paint_filled(ui.painter(), rect, icon, colour, inner);
        match answer {
            Ok(hello) => {
                let text = format!(
                    "Python {} with numpy {}, {}",
                    hello.python, hello.numpy, hello.executable
                );
                ui.add(egui::Label::new(small(text).color(t.text_secondary)).wrap());
            }
            Err(failure) => {
                let text = small(failure.text.clone()).color(t.text_error);
                let label = ui.add(egui::Label::new(text).wrap());
                if !failure.detail.is_empty() {
                    label.hint(failure.detail.clone());
                }
            }
        }
    });
}
