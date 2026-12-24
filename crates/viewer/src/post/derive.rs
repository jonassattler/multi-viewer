//! The Derived Menu: which scripts take a series, what each does, and its settings, range and
//! alias, all set before anything is made.
//!
//! And in the Analysis tab what floats under the row of a series once the pointer rests on it: to
//! add a time series, an analysis or highlights made from it, each with the menu of its scripts. In
//! the KPIs tab it is KPIs alone, and of a group or a file as well.

use egui::{vec2, Color32, CornerRadius, Id, Rect, RichText, Sense, Ui, UiBuilder, Vec2};
use serde_json::Value;

use super::ui::{field, field_name, none_of, range_field, sentence, to_all, FIELD_W};
use super::{Changed, MadeOf, Order, Range, Registry, Script, ScriptKind};
use crate::app::{Action, App};
use crate::carbon::{self, Button, Hint, Severity};
use crate::names::Name;
use crate::search::Pattern;

/// The dialog while it is open.
pub struct Derive {
    source: MadeOf,
    search: String,
    /// The script that is picked, by its key.
    pub script: Option<String>,
    settings: Changed,
    range: Range,
    alias: String,
    /// Whether KPIs are made of all that is like the source.
    to_all: bool,
    /// Not shown yet: its search takes the keys once it is.
    fresh: bool,
}

/// Where it drew its widgets.
#[derive(Clone, Debug)]
pub struct Geom {
    pub search: Rect,
    /// The scripts in sight, by their keys.
    pub scripts: Vec<(String, Rect)>,
    /// The fields of the script that is picked, by the names of its settings.
    pub fields: Vec<(String, Rect)>,
    pub options: Vec<(String, Rect)>,
    pub alias: Rect,
    /// The box that has KPIs made of all that is like the source, where there is anything.
    pub to_all: Option<Rect>,
    pub cancel: Rect,
    pub add: Rect,
}

const WIDTH: f32 = 720.0;
/// The list of the scripts, and how tall it and what is beside it are.
const LIST_W: f32 = 256.0;
const BODY_H: f32 = 360.0;
const ROW_H: f32 = 32.0;

impl Derive {
    pub fn new(source: MadeOf) -> Derive {
        Derive {
            source,
            search: String::new(),
            script: None,
            settings: Changed::new(),
            range: Range::Whole,
            alias: String::new(),
            to_all: false,
            fresh: true,
        }
    }

    /// Pick a script: its settings are at its defaults then.
    fn pick(&mut self, app: &App, script: &Script) {
        self.settings = app.channels_for(self.source, script);
        self.range = Range::Whole;
        self.script = Some(script.key.clone());
    }

    fn order(&self) -> Option<Order> {
        Some(Order {
            source: self.source,
            script: self.script.clone()?,
            settings: self.settings.clone(),
            range: self.range,
            alias: self.alias.clone(),
        })
    }
}

/// The Derived Menu, if it is open: a dialog over everything else.
pub fn dialog(ctx: &egui::Context, app: &mut App) {
    app.post.last.derive = None;
    let Some(mut draft) = app.post.derive.take() else { return };
    // Its file was closed while it was open.
    if !app.can_process(draft.source) {
        return;
    }
    let mut geom = Geom {
        search: Rect::NOTHING,
        scripts: Vec::new(),
        fields: Vec::new(),
        options: Vec::new(),
        alias: Rect::NOTHING,
        to_all: None,
        cancel: Rect::NOTHING,
        add: Rect::NOTHING,
    };
    let mut answer = None;
    let mut acts = Vec::new();
    let width = WIDTH.min(ctx.content_rect().width() - 32.0);
    let height = BODY_H.min(ctx.content_rect().height() - 232.0).max(160.0);
    let app_ref = &*app;
    let modal = carbon::modal(ctx, "derived menu", width, |ui| {
        carbon::modal_body(ui, "Derived Menu", |ui| {
            let of = app_ref.source_name(draft.source);
            let t = carbon::of(ui);
            ui.label(of.job_on(&carbon::sans(carbon::BODY), t.text_secondary, t.layer_01));
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let left = rect.with_max_x(rect.left() + LIST_W);
            let mut list = ui.new_child(UiBuilder::new().max_rect(left).id_salt("scripts"));
            scripts(&mut list, app_ref, &mut draft, &mut geom, &mut acts);
            let right = rect.with_min_x(left.right() + 24.0);
            let mut about = ui.new_child(UiBuilder::new().max_rect(right).id_salt("script"));
            about.set_clip_rect(right.expand(4.0).intersect(ui.clip_rect()));
            script(&mut about, app_ref, &mut draft, &mut geom);
        });
        let can = draft.script.as_ref().is_some_and(|key| {
            let script = app_ref.post.script(key);
            script.is_some_and(|script| script.error.is_none())
        });
        let [cancel, add] = carbon::button_row(
            ui,
            width,
            [(Button::secondary("Cancel"), true), (Button::primary("Add"), can)],
        );
        (geom.cancel, geom.add) = (cancel.rect, add.rect);
        if cancel.clicked() {
            answer = Some(false);
        }
        if add.clicked() {
            answer = Some(true);
        }
    });
    if answer.is_none() && carbon::left(&modal) {
        answer = Some(false);
    }
    for act in acts {
        app.act(act);
    }
    app.post.last.derive = Some(geom);
    match answer {
        Some(true) => {
            if let Some(order) = draft.order() {
                let kind = app.post.script(&order.script).map(|s| s.kind);
                app.act(match draft.to_all && kind == Some(ScriptKind::Kpi) {
                    true => Action::AddOrders(app.orders_for_all(&order)),
                    false => Action::AddOrder(order),
                });
            }
        }
        Some(false) => {}
        None => app.post.derive = Some(draft),
    }
}

/// The scripts that take the series, by their categories, and the search over them.
fn scripts(ui: &mut Ui, app: &App, draft: &mut Derive, geom: &mut Geom, acts: &mut Vec<Action>) {
    let t = carbon::of(ui);
    let search =
        carbon::search(ui, &mut draft.search, "derived menu search", "Search scripts", 32.0);
    geom.search = search.rect;
    if std::mem::take(&mut draft.fresh) {
        search.request_focus();
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let registry = &app.post.registry;
    match registry {
        Registry::Unknown | Registry::Loading => {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(carbon::spinner(ui, 16.0));
                ui.label("Reading the scripts…");
            });
            return;
        }
        Registry::Failed(failure) => {
            ui.add_space(8.0);
            carbon::notification(ui, Severity::Error, |ui| sentence(ui, &failure.text));
            return;
        }
        Registry::Loaded(_) => {}
    }
    let mut all = app.scripts_for(draft.source);
    all.retain(|s| !app.on_kpis() || s.kind == ScriptKind::Kpi);
    if all.is_empty() {
        ui.add_space(8.0);
        ui.label(none_of(app, app.on_kpis().then_some(ScriptKind::Kpi)));
        ui.add_space(8.0);
        let add = ui.add(Button::secondary("Add Example Scripts"));
        geom.scripts.push(("Add Example Scripts".to_owned(), add.rect));
        if add.clicked() {
            acts.push(Action::AddExamples);
        }
        return;
    }
    let pattern = Pattern::new(&draft.search, false);
    let found: Vec<&Script> = all
        .into_iter()
        .filter(|s| {
            let texts = [s.name.as_str(), s.key.as_str(), s.description.as_str()];
            pattern.is_empty() || texts.iter().any(|text| pattern.matches(text))
        })
        .collect();
    if found.is_empty() {
        ui.add_space(8.0);
        ui.label(carbon::key(ui, "No script is called that"));
        return;
    }
    // What is picked is one of those that are seen.
    if !found.iter().any(|s| draft.script.as_ref() == Some(&s.key)) {
        if let Some(first) = found.iter().find(|s| s.error.is_none()) {
            draft.pick(app, first);
        }
    }
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("derived scripts").show(ui, |ui| {
        let mut above = None;
        let mut within: Vec<&str> = Vec::new();
        for s in found {
            if above.replace(s.kind) != Some(s.kind) {
                ui.add_space(8.0);
                super::ui::kind_heading(ui, s.kind);
                within.clear();
            }
            let folders = s.folders();
            let same = within.iter().zip(&folders).take_while(|(a, b)| a == b).count();
            for (deep, name) in folders.iter().enumerate().skip(same) {
                folder(ui, name, deep);
            }
            within = folders;
            let deep = within.len() as f32 * DEEPER;
            let size = vec2(ui.available_width(), ROW_H);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            geom.scripts.push((s.key.clone(), rect));
            let id = Id::unique(("derived script", &s.key));
            let response = ui.interact(rect, id, Sense::click());
            let picked = draft.script.as_ref() == Some(&s.key);
            let ground = match (picked, response.hovered()) {
                (true, true) => t.layer_selected_hover_01,
                (true, false) => t.layer_selected_01,
                (false, true) => t.layer_hover_01,
                (false, false) => Color32::TRANSPARENT,
            };
            ui.painter().rect_filled(rect, CornerRadius::ZERO, ground);
            if picked {
                let mark = rect.with_max_x(rect.left() + 3.0);
                ui.painter().rect_filled(mark, CornerRadius::ZERO, s.kind.colour(t));
            }
            let ink = match (s.error.is_some(), picked) {
                (true, _) => t.text_disabled,
                (false, true) => t.text_primary,
                (false, false) => t.text_secondary,
            };
            let font = carbon::sans(carbon::BODY);
            let mut left = rect.left() + 16.0 + deep;
            if s.ai.is_some() {
                let at = egui::pos2(left + carbon::AI_MINI / 2.0, rect.center().y);
                let at = Rect::from_center_size(at, Vec2::splat(carbon::AI_MINI));
                carbon::paint_ai_label(ui.painter(), t, at, false);
                left += carbon::AI_MINI + 8.0;
            }
            let name = Name::plain(s.title.clone());
            let name = name.fitted(ui.ctx(), &font, rect.right() - 16.0 - left);
            let galley = ui.fonts_mut(|f| f.layout_job(name.job(&font, ink)));
            let at = egui::pos2(left, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(at, galley, ink);
            if response.clicked() && !picked {
                draft.pick(app, s);
            }
            if let Some(error) = &s.error {
                response.hint(format!("{} cannot be used: {}", super::file_of(&s.key), error.text));
            }
        }
    });
}

/// How much further in what is in a folder is than the folder.
const DEEPER: f32 = 16.0;

/// The line of a folder over the scripts in it.
fn folder(ui: &mut Ui, name: &str, deep: usize) {
    let t = carbon::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let left = rect.left() + 16.0 + deep as f32 * DEEPER;
    let icon = egui::pos2(left + 8.0, rect.center().y);
    let icon = Rect::from_center_size(icon, Vec2::splat(16.0));
    carbon::paint_icon(ui.painter(), icon, carbon::Icon::Folder, t.icon_secondary);
    let font = carbon::sans(carbon::LABEL);
    let name = Name::plain(name).fitted(ui.ctx(), &font, rect.right() - 16.0 - icon.right() - 8.0);
    let galley = ui.fonts_mut(|f| f.layout_job(name.job(&font, t.text_secondary)));
    let left = icon.right() + 8.0;
    carbon::paint_centred(ui.painter(), left, icon.center().y, galley, 0.0, t.text_secondary);
}

/// What the script that is picked does, and what there is to set of it.
fn script(ui: &mut Ui, app: &App, draft: &mut Derive, geom: &mut Geom) {
    let t = carbon::of(ui);
    let picked = draft.script.as_ref().and_then(|key| app.post.script(key));
    let Some(s) = picked else { return };
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("derived script").show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            carbon::paint_icon(ui.painter(), rect, s.kind.icon(), s.kind.colour(t));
            if let Some(by) = &s.ai {
                carbon::ai_label(ui, carbon::AI_MINI, |ui| {
                    let what = format!("The script \"{}\" was written by an AI.", s.name);
                    crate::ai::label::explain(ui, &what, by);
                });
            }
            let name = RichText::new(&s.name).font(carbon::semibold(carbon::BODY));
            ui.add(egui::Label::new(name.color(s.kind.colour(t))).truncate());
        });
        if let Some(error) = &s.error {
            carbon::notification(ui, Severity::Error, |ui| sentence(ui, &error.text));
            return;
        }
        if !s.description.is_empty() {
            sentence(ui, &s.description);
        }
        ui.add_space(8.0);
        let salt = ("derive", draft.source);
        for setting in &s.settings {
            let now = draft.settings.get(&setting.name).unwrap_or(&setting.default).clone();
            let (rect, new) = field(ui, app, salt, draft.source, setting, &now, &mut geom.options);
            geom.fields.push((setting.name.clone(), rect));
            if let Some(value) = new {
                set(&mut draft.settings, &setting.name, value, &setting.default);
            }
        }
        if app.can_be_limited(s.kind, draft.source) {
            let new = range_field(ui, app, salt, draft.source, draft.range, &mut geom.fields);
            draft.range = new.unwrap_or(draft.range);
        }
        ui.horizontal(|ui| {
            field_name(ui, "Alias");
            let size = vec2(FIELD_W, 24.0);
            let hint = "None";
            let alias = carbon::text_field(ui, &mut draft.alias, "derived menu alias", hint, size);
            geom.alias = alias.rect;
            alias.hint("Another name for it, shown in italics before its own");
        });
        if let Some((text, hint)) = to_all(app, draft.source).filter(|_| s.kind == ScriptKind::Kpi)
        {
            ui.add_space(4.0);
            let tick = carbon::checkbox(ui, &mut draft.to_all, text);
            geom.to_all = Some(tick.rect);
            tick.hint(hint);
        }
    });
}

/// Keep what a setting is set to, unless that is its default.
fn set(settings: &mut Changed, name: &str, value: Value, default: &Value) {
    if value == *default {
        settings.remove(name);
    } else {
        settings.insert(name.to_owned(), value);
    }
}
