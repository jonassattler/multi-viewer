//! What is seen of post processing but for the rows of the tree: the menu of scripts the
//! function icon of a series opens, the menu of a result's settings, and the dialog of
//! Options ▸ Post Processing.

use std::fmt::Debug;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{vec2, CornerRadius, Id, Rect, RichText, Sense, Ui, Vec2};
use serde_json::{json, Value};
use tsmodel::SeriesId;

use super::derived::check_job;
use super::python::Stopper;
use super::source::{scripts_in, Source};
use super::{
    channel, channel_of, default_folder, default_python, said, Config, Failure, Hello, Kind,
    MadeOf, Order, PostSettings, Range, Registry, ScriptKind, Setting,
};
use crate::app::{Action, App};
use crate::carbon::{self, Button, Hint, Icon, Severity, Size};
use crate::chrome;
use crate::files::{FileId, Pick, SeriesKey};
use crate::names::Name;
use crate::search::Pattern;
use crate::settings::Settings;

/// Where things were drawn last frame: the self-test drives them through egui headless, and can
/// only click where something is.
#[derive(Clone, Debug, Default)]
pub struct Last {
    /// The function icon of every series whose row is in sight.
    pub functions: Vec<(SeriesKey, Rect)>,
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
    /// What can be added to the row of the tree the pointer is on, and the Derived Menu.
    pub adds: Vec<(ScriptKind, Rect)>,
    pub derive: Option<super::derive::Geom>,
}

/// Where the dialog drew its widgets.
#[derive(Clone, Copy, Debug)]
pub struct Geom {
    pub python: Rect,
    pub folder: Rect,
    /// The scripts in the folder, and the text of the one that is picked.
    pub script: Rect,
    pub source: Rect,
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

/// The function icon of a series, and the menu of scripts it opens.
pub fn function_button(ui: &mut Ui, app: &mut App, rect: Rect, key: SeriesKey, plottable: bool) {
    let id = ui.scope_id().with(("function", key.file, key.series.0));
    let t = carbon::of(ui);
    app.post.last.functions.push((key, rect));
    if !plottable {
        let response = ui.interact(rect, id, Sense::hover());
        let at = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
        carbon::paint_icon(ui.painter(), at, Icon::FunctionMath, t.icon_disabled);
        response.hint("Post processing takes numbers, and these are none");
        return;
    }
    let response = ui.interact(rect, id, Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    row_button(ui, rect, &response, (Icon::FunctionMath, ScriptKind::TimeSeries), open);
    if response.clicked() && !open {
        app.want_scripts();
    }
    let response = response.hint("Post processing: have a script make something of it");
    let mut acts = Vec::new();
    let shown =
        carbon::menu(&response).show(|ui| script_menu(ui, app, key.into(), None, &mut acts));
    if let Some(menu) = shown {
        app.post.last.items = menu.inner.items;
        app.post.last.says = menu.inner.says;
    }
    for a in acts {
        app.act(a);
    }
}

/// A sentence in a menu, which would space its words to fill the line as it makes its items
/// fill it.
pub(super) fn sentence(ui: &mut Ui, text: &str) {
    ui.vertical(|ui| ui.label(text));
}

/// What opens the Derived Menu, and what that is.
pub const OPEN_DERIVED: &str = "Open Derived Menu";
pub const DERIVED_HINT: &str =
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
                let mut above = None;
                for s in scripts {
                    if above.replace(s.kind) != Some(s.kind) {
                        kind_heading(ui, s.kind);
                    }
                    // Two can have one name, as a copy that is being changed.
                    ui.push_id(&s.key, |ui| match &s.error {
                        Some(e) => {
                            ui.add_enabled_ui(false, |ui| item(ui, &s.name))
                                .inner
                                .hint_disabled(format!("{}.py cannot be used: {}", s.key, e.text));
                        }
                        None => {
                            let response = item(ui, &s.name);
                            let response = match s.description.as_str() {
                                "" => response,
                                text => response.hint(text),
                            };
                            if response.clicked() {
                                acts.push(match (s.kind, all) {
                                    (ScriptKind::Kpi, true) => {
                                        let order = Order::new(source, &s.key);
                                        Action::AddOrders(app.orders_for_all(&order))
                                    }
                                    _ => Action::AddResult(source, s.key.clone()),
                                });
                                ui.close();
                            }
                        }
                    });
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
    if item(ui, OPEN_DERIVED).hint(DERIVED_HINT).clicked() {
        acts.push(Action::DeriveDialog(source));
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

/// What is to be made of `now` and what may be, where it can be limited.
pub fn range_field(ui: &mut Ui, salt: impl Hash + Debug, now: Range) -> (Rect, Option<Range>) {
    ui.horizontal(|ui| {
        field_name(ui, "Range");
        let mut picked = now;
        let field = carbon::Dropdown::new(("post range", salt), now.label()).width(FIELD_W);
        let response = field.show(ui, |ui| {
            for range in Range::ALL {
                carbon::option(ui, &mut picked, range, range.label());
            }
        });
        let hint = "All of the series, or only the times the plots of the Time Series tab show: \
                    then it is made again whenever those are others";
        (response.hint(hint).rect, (picked != now).then_some(picked))
    })
    .inner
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
            let (rect, new) = field(ui, app, id, source, s, now, &mut options);
            fields.push((s.name.clone(), rect));
            if let Some(value) = new {
                acts.push(Action::SetResult(id, Some((s.name.clone(), value))));
            }
        }
        if limited {
            let (rect, new) = range_field(ui, id, range);
            fields.push(("range".to_owned(), rect));
            if let Some(range) = new {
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

/// A setting: its name and its field, of the kind its default says, for a script on `source`.
/// Where the field is, and what it was set to, if it was. What an open list of series offers goes
/// into `options`.
pub fn field(
    ui: &mut Ui,
    app: &App,
    id: impl Hash + Debug + Copy,
    source: MadeOf,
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
            Kind::Channel(_) => channel_field(ui, app, (id, &s.name), source, now, options),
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
    /// The folder whose scripts are listed, its scripts or why there are none to list, and the
    /// one of them that is shown.
    listed: Option<PathBuf>,
    scripts: Result<Vec<String>, String>,
    pub script: String,
    pub source: Source,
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
            script: String::new(),
            source: Source::default(),
        }
    }

    /// List the scripts of the folder that is named, if it is another than the one listed, and
    /// have the text of the one that is picked: the first, until another is.
    fn look(&mut self) {
        let folder = self.settings().folder();
        if self.listed.as_ref() != Some(&folder) {
            self.scripts = match scripts_in(&folder) {
                Ok(scripts) if scripts.is_empty() => {
                    Err("There are no scripts in this folder.".to_owned())
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    Err("There is no such folder yet.".to_owned())
                }
                other => other.map_err(|e| format!("The folder cannot be read: {e}")),
            };
            self.listed = Some(folder.clone());
        }
        if let Ok(scripts) = &self.scripts {
            if !scripts.contains(&self.script) {
                self.script = scripts.first().cloned().unwrap_or_default();
            }
            self.source.read(&folder.join(&self.script), 0);
        }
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

const MODAL_W: f32 = 640.0;
/// The two buttons beside each field.
const BUTTON_W: f32 = 120.0;
/// The text of a script: how tall at the most and at the least, and how much of the window's
/// height the rest of the dialog needs.
const SOURCE_H: std::ops::RangeInclusive<f32> = 72.0..=240.0;
const REST_H: f32 = 472.0;

/// Options ▸ Post Processing, if it is open: a dialog over everything else.
pub fn dialog(ctx: &egui::Context, app: &mut App) {
    app.post.last.dialog = None;
    let Some(mut draft) = app.post.draft.take() else { return };
    let mut answer = None;
    let mut writing = false;
    let mut geom = Geom {
        python: Rect::NOTHING,
        folder: Rect::NOTHING,
        script: Rect::NOTHING,
        source: Rect::NOTHING,
        discard: Rect::NOTHING,
        apply: Rect::NOTHING,
    };
    let modal = carbon::modal(ctx, "post processing", MODAL_W, |ui| {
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
            carbon::helper(
                ui,
                "Every Python file in its folders timeseries, analysis, highlights and kpi is a \
                 script, except those whose name begins with _.",
            );

            // Once a folder is written: what is in it.
            if !naming {
                draft.look();
            }
            ui.add_space(8.0);
            ui.label(carbon::key(ui, "Scripts in This Folder"));
            let scripts = draft.scripts.as_deref().unwrap_or_default();
            let shown = if scripts.is_empty() { "No scripts" } else { &draft.script };
            let mut picked = draft.script.clone();
            let width = ui.available_width();
            let field = ui.add_enabled_ui(!scripts.is_empty(), |ui| {
                let list = carbon::Dropdown::new("post script", shown);
                list.width(width).height(32.0).pad(16.0).show(ui, |ui| {
                    for s in scripts {
                        carbon::option(ui, &mut picked, s.clone(), s.as_str());
                    }
                })
            });
            geom.script = field.inner.rect;
            let height = ui.ctx().content_rect().height() - REST_H;
            let height = height.clamp(*SOURCE_H.start(), *SOURCE_H.end());
            match &draft.scripts {
                Ok(_) => {
                    geom.source = draft.source.show(ui, "post source", height, false).rect;
                }
                Err(why) => {
                    carbon::helper(ui, why);
                }
            }
            draft.script = picked;
        });
        let [discard, apply] = carbon::modal_buttons(ui, MODAL_W, "Discard", "Apply");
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
            app.set_settings(Settings { post: draft.settings(), ..app.settings.clone() });
        }
        Some(false) => {}
        None => {
            // Once a name is written: which Python is it?
            let config: Config = draft.settings().config();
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
