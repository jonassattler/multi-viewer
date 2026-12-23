//! The Derived Menu: which scripts take a series, what each does, and its settings, range and
//! alias, all set before anything is made.
//!
//! And in the Analysis tab what floats under the row of a series once the pointer rests on it: to
//! add a time series, an analysis or highlights made from it, each with the menu of its scripts. In
//! the KPIs tab it is KPIs alone, and of a group or a file as well.

use std::time::Duration;

use egui::{vec2, Color32, CornerRadius, Id, Rect, RichText, Sense, Ui, UiBuilder, Vec2};
use serde_json::Value;

use super::ui::{field, field_name, none_of, range_field, script_menu, sentence, to_all, FIELD_W};
use super::{Changed, MadeOf, Order, Range, Registry, Script, ScriptKind};
use crate::app::{Action, App};
use crate::carbon::{self, Button, Hint, Icon, Severity};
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
            ui.label(of.job(&carbon::sans(carbon::BODY), carbon::of(ui).text_secondary));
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
        for s in found {
            if above.replace(s.kind) != Some(s.kind) {
                ui.add_space(8.0);
                super::ui::kind_heading(ui, s.kind);
            }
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
            let name = Name::plain(s.name.clone());
            let name = name.fitted(ui.ctx(), &font, rect.width() - 32.0);
            let galley = ui.fonts_mut(|f| f.layout_job(name.job(&font, ink)));
            let at = egui::pos2(rect.left() + 16.0, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(at, galley, ink);
            if response.clicked() && !picked {
                draft.pick(app, s);
            }
            if let Some(error) = &s.error {
                response.hint(format!("{}.py cannot be used: {}", s.key, error.text));
            }
        }
    });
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
            let (rect, new) = range_field(ui, salt, draft.range);
            geom.fields.push(("range".to_owned(), rect));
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

// --- what floats under a row -----------------------------------------------------------------

/// How long the pointer rests on a row until what can be added under it is there.
const REST: f64 = 0.3;

/// The row the pointer is on in the tree, and since when it rests there.
#[derive(Clone, Copy, Debug)]
pub struct Rests {
    key: MadeOf,
    row: Rect,
    since: f64,
    /// Whether it floats.
    open: bool,
}

/// What is added under a row of the tree, and is said there.
fn offered(kind: ScriptKind, kpis: bool) -> &'static [(ScriptKind, &'static str)] {
    const ALL: &[(ScriptKind, &str)] = &[
        (ScriptKind::TimeSeries, "Add Derived Time Series"),
        (ScriptKind::Analysis, "Add Derived Analysis"),
        (ScriptKind::Highlight, "Add Highlights"),
    ];
    match kind {
        // In the KPIs tab nothing else can be added.
        ScriptKind::TimeSeries if kpis => &[(ScriptKind::Kpi, "Add KPIs")],
        _ if kpis => &[],
        ScriptKind::TimeSeries => ALL,
        // It is not over time, and neither is what is made of it.
        ScriptKind::Analysis => &ALL[1..],
        ScriptKind::Highlight | ScriptKind::Kpi => &[],
    }
}

/// In the Analysis tab, under the row of a series that the pointer rests on: what can be made of
/// it. In the KPIs tab under that of a group or a file, too. `rows` are those in sight with what can
/// be processed and where the checkbox of what is made from it would be, `list` where the tree is.
pub fn float(ui: &Ui, app: &mut App, rows: &[(MadeOf, Rect, f32)], list: Rect) {
    app.post.last.adds.clear();
    let ctx = ui.ctx();
    let now = ui.input(|i| i.time);
    let still = ui.input(|i| i.pointer.velocity().length() < 40.0 && !i.pointer.any_down());
    let menu_open = egui::Popup::is_any_open(ctx);
    let id = Id::unique("add under a row");
    // On which row it is, where nothing is over that.
    let at = ui.input(|i| i.pointer.hover_pos()).filter(|p| list.contains(*p));
    let on = at.filter(|p| ctx.layer_id_at(*p).is_none_or(|l| l == ui.layer_id()));
    let on = on.and_then(|p| rows.iter().find(|(_, row, _)| row.contains(p)));
    let floating = at.is_some_and(|p| {
        ctx.layer_id_at(p).is_some_and(|l| l == egui::LayerId::new(egui::Order::Middle, id))
    });
    let was = app.tree.rests;
    app.tree.rests = match (was, on) {
        // In what floats, or in a menu of it, the row it is of stays. So it does while that is
        // where it was: the list can be scrolled under it.
        (Some(rests), _) if rests.open && (floating || menu_open) => {
            rows.iter().any(|(key, row, _)| *key == rests.key && *row == rests.row).then_some(rests)
        }
        (Some(rests), Some((key, row, _))) if rests.key == *key && rests.row == *row => {
            let since = if still || rests.open { rests.since } else { now };
            Some(Rests { since, open: rests.open || now - since >= REST, ..rests })
        }
        (_, Some((key, row, _))) if !menu_open && ui.is_enabled() => {
            Some(Rests { key: *key, row: *row, since: now, open: false })
        }
        _ => None,
    };
    let Some(rests) = app.tree.rests else { return };
    if !rests.open {
        ctx.request_repaint_after(Duration::from_secs_f64(REST));
        return;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) && !menu_open {
        // Until the pointer is on another row.
        app.tree.rests = Some(Rests { since: f64::INFINITY, open: false, ..rests });
        return;
    }
    let Some(&(key, row, left)) = rows.iter().find(|(key, ..)| *key == rests.key) else { return };
    let kind = key.series().map_or(ScriptKind::TimeSeries, |key| app.kind_of(key));
    let kinds = offered(kind, app.on_kpis());
    // Above it where there is no room below.
    let height = row.height() * kinds.len() as f32;
    let top = match row.bottom() + height > list.bottom() && row.top() - height >= list.top() {
        true => row.top() - height,
        false => row.bottom(),
    };
    let mut acts = Vec::new();
    let (mut adds, mut items, mut says) = (Vec::new(), None, None);
    let app_ref = &*app;
    let mut want = false;
    let area = egui::Area::new(id).order(egui::Order::Middle).constrain(false);
    area.fixed_pos(egui::pos2(left - 8.0, top)).show(ctx, |ui| {
        carbon::on_layer(ui);
        let t = carbon::of(ui);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let width = (row.right() - left + 8.0).max(60.0);
        let all = Rect::from_min_size(ui.cursor().min, vec2(width, height));
        ui.painter().add(ui.visuals().popup_shadow.as_shape(all, CornerRadius::ZERO));
        ui.painter().rect_filled(all, CornerRadius::ZERO, t.layer_01);
        for &(kind, name) in kinds {
            let (rect, response) =
                ui.allocate_exact_size(vec2(width, row.height()), Sense::click());
            adds.push((kind, rect));
            let open =
                egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
            if response.hovered() || open {
                ui.painter().rect_filled(rect, CornerRadius::ZERO, t.layer_hover_01);
            }
            let ink = kind.colour(t);
            let icon = Rect::from_min_size(
                egui::pos2(rect.left() + 8.0, rect.center().y - 8.0),
                Vec2::splat(16.0),
            );
            carbon::paint_icon(ui.painter(), icon, Icon::Add, ink);
            let font = carbon::sans(carbon::BODY);
            let name = Name::plain(name.to_owned());
            let name = name.fitted(ui.ctx(), &font, rect.right() - icon.right() - 16.0);
            let galley = ui.fonts_mut(|f| f.layout_job(name.job(&font, ink)));
            let at = egui::pos2(icon.right() + 8.0, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(at, galley, ink);
            want |= response.clicked() && !open;
            let kind = Some(kind);
            let shown =
                carbon::menu(&response).show(|ui| script_menu(ui, app_ref, key, kind, &mut acts));
            if let Some(menu) = shown {
                (items, says) = (Some(menu.inner.items), menu.inner.says);
            }
        }
    });
    if want {
        app.want_scripts();
    }
    app.post.last.adds = adds;
    if let Some(items) = items {
        (app.post.last.items, app.post.last.says) = (items, says);
    }
    if acts.iter().any(|act| !matches!(act, Action::ToAll(_))) {
        app.tree.rests = None;
    }
    for act in acts {
        app.act(act);
    }
}
