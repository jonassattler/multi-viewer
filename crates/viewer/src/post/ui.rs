//! What is seen of post processing but for the rows of the tree: the menu of scripts the
//! function icon of a series opens, the menu of a result's settings, and the dialog of
//! Options ▸ Post Processing.

use std::path::{Path, PathBuf};

use egui::{vec2, CornerRadius, Id, Rect, RichText, Sense, Ui, Vec2};
use serde_json::{json, Value};

use super::derived::check_job;
use super::python::Stopper;
use super::source::{scripts_in, Source};
use super::{
    default_folder, default_python, said, Config, Failure, Hello, Kind, PostSettings, Registry,
    Setting,
};
use crate::app::{Action, App};
use crate::carbon::{self, Button, Hint, Icon, Severity, Size};
use crate::chrome;
use crate::files::{FileId, Pick, SeriesKey};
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
    /// The fields of the menu of settings while it is open, by the settings' names.
    pub fields: Vec<(String, Rect)>,
    pub reset: Option<Rect>,
    /// The status line's Stop.
    pub stop: Option<Rect>,
    pub dialog: Option<Geom>,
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

/// An icon button of a tree row: teal, on the ground of a button whose menu is open while
/// `open`.
fn row_button(ui: &Ui, rect: Rect, response: &egui::Response, icon: Icon, open: bool) {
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
    carbon::paint_icon(ui.painter(), at, icon, t.post_process);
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
    row_button(ui, rect, &response, Icon::FunctionMath, open);
    if response.clicked() && !open {
        app.want_scripts();
    }
    let response = response.hint("Post processing: make another series of this one");
    let mut acts = Vec::new();
    let shown = carbon::menu(&response).show(|ui| script_menu(ui, app, key, &mut acts));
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
fn sentence(ui: &mut Ui, text: &str) {
    ui.vertical(|ui| ui.label(text));
}

/// How wide the menu of scripts is at most where it says something at length.
const MENU_W: f32 = 320.0;
/// How tall its list of scripts is before it scrolls.
const LIST_H: f32 = 384.0;

/// Where a menu of scripts drew its items, and what it said where it has none.
pub struct ScriptMenu {
    pub items: Vec<(String, Rect)>,
    pub says: Option<String>,
}

/// The scripts, each of which makes another series of `key`, and what is done with them.
pub fn script_menu(ui: &mut Ui, app: &App, key: SeriesKey, acts: &mut Vec<Action>) -> ScriptMenu {
    ui.spacing_mut().item_spacing.y = 0.0;
    let registry = &app.post.registry;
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
    heading(ui, "Post Processing");
    match registry {
        Registry::Unknown | Registry::Loading => carbon::in_menu(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(carbon::spinner(ui, 16.0));
                say(ui, "Reading the scripts…");
            });
        }),
        Registry::Failed(failure) => carbon::in_menu(ui, |ui| {
            ui.set_width(MENU_W);
            carbon::notification(ui, Severity::Error, |ui| say(ui, &failure.text));
        }),
        Registry::Loaded(scripts) if scripts.is_empty() => {
            carbon::in_menu(ui, |ui| say(ui, "There are no scripts in the folder yet."));
            if item(ui, "Add example scripts")
                .hint(format!("Into {}", app.settings.post.folder().display()))
                .clicked()
            {
                acts.push(Action::AddExamples);
            }
        }
        Registry::Loaded(scripts) => {
            egui::ScrollArea::vertical().max_height(LIST_H).show(ui, |ui| {
                for s in scripts {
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
                                acts.push(Action::AddResult(key, s.key.clone()));
                                ui.close();
                            }
                        }
                    });
                }
            });
        }
    }
    carbon::menu_divider(ui);
    let reading = matches!(registry, Registry::Loading);
    if ui
        .add_enabled_ui(!reading, |ui| item(ui, "Reload scripts"))
        .inner
        .hint("Read the scripts again, and make anew what they made")
        .clicked()
    {
        acts.push(Action::ReloadScripts);
    }
    if item(ui, "Open scripts folder")
        .hint(app.settings.post.folder().display().to_string())
        .clicked()
    {
        acts.push(Action::OpenScripts);
        ui.close();
    }
    if item(ui, "Python and folder…")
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
    row_button(ui, rect, &response, Icon::Settings, open);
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
const FIELD_W: f32 = 160.0;

fn settings_menu(ui: &mut Ui, app: &mut App, id: FileId) {
    let Some(d) = app.result(id) else { return };
    let (set, failure) = (d.settings.clone(), d.failure.clone().filter(|_| !d.busy()));
    let name = d.name.clone();
    let settings = app.post.script(&d.script).map(|s| s.settings.clone()).unwrap_or_default();
    let mut fields = Vec::new();
    carbon::in_menu(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        ui.set_width(NAME_W + 8.0 + FIELD_W);
        ui.label(RichText::new(name).font(carbon::semibold(carbon::BODY)));
        for s in &settings {
            let now = set.get(&s.name).unwrap_or(&s.default);
            let (rect, new) = field(ui, id, s, now);
            fields.push((s.name.clone(), rect));
            if let Some(value) = new {
                app.act(Action::SetResult(id, Some((s.name.clone(), value))));
            }
        }
        if let Some(failure) = &failure {
            ui.add_space(4.0);
            carbon::notification(ui, Severity::Error, |ui| sentence(ui, &failure.text));
        }
        ui.add_space(4.0);
        let reset = Button::ghost("Reset to defaults").size(Size::Xs);
        let reset = ui.add_enabled(!set.is_empty(), reset);
        app.post.last.reset = Some(reset.rect);
        if reset.clicked() {
            app.act(Action::SetResult(id, None));
        }
    });
    app.post.last.fields = fields;
}

/// What a number changes by for each point it is dragged: a hundredth of what it is, or of its
/// default where that is more, so that it gets to zero and past it.
fn drag_speed(now: &Value, default: &Value) -> f64 {
    let size = |v: &Value| v.as_f64().unwrap_or_default().abs();
    let usual = if size(default) == 0.0 { 1.0 } else { size(default) };
    size(now).max(usual) * 0.01
}

/// A setting: its name and its field, of the kind its default says. Where the field is, and
/// what it was set to, if it was.
fn field(ui: &mut Ui, id: FileId, s: &Setting, now: &Value) -> (Rect, Option<Value>) {
    let size = vec2(FIELD_W, 24.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(NAME_W, 24.0), Sense::hover());
        let ink = carbon::of(ui).text_secondary;
        let mut job =
            egui::text::LayoutJob::simple_singleline(s.title(), carbon::sans(carbon::BODY), ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(NAME_W);
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let at = egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, ink);
        // While a number is written, or dragged, the pointer is off its field.
        let number = |ui: &mut Ui, value: egui::DragValue<'_>| {
            let response = ui.add_sized(size, value.update_while_editing(false));
            carbon::underline(ui, response.rect);
            response.rect
        };
        match &s.kind {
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
const REST_H: f32 = 440.0;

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
            ui.add_space(8.0);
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
            ui.label(carbon::key(ui, "Scripts folder"));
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
            let t = carbon::of(ui);
            ui.label(
                RichText::new(
                    "Every Python file in it is a script, except those whose name begins with _.",
                )
                .size(carbon::LABEL)
                .color(t.text_helper),
            );

            // Once a folder is written: what is in it.
            if !naming {
                draft.look();
            }
            ui.add_space(8.0);
            ui.label(carbon::key(ui, "Scripts in this folder"));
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
                    ui.label(RichText::new(why).size(carbon::LABEL).color(t.text_helper));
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
    if answer.is_none()
        && modal.is_top_modal
        && !modal.any_popup_open
        && ctx.input(|i| i.key_pressed(egui::Key::Escape))
    {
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
