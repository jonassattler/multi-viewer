//! What *Detailed Post Processing* opens: which scripts take a series, what each does, and its settings,
//! range and alias, all set before anything is made.

use egui::{vec2, CornerRadius, Rect, RichText, Sense, Ui, UiBuilder, Vec2};
use serde_json::Value;

use super::browse::{self, Browse};
use super::ui::{field, field_name, none_of, range_field, sentence, to_all, FIELD_W};
use super::{Changed, Kind, MadeOf, Order, Range, Registry, Script, ScriptKind};
use crate::app::{Action, App};
use crate::carbon::{self, Button, Hint, Severity};
use crate::names::Name;
use crate::tr;

/// The dialog while it is open.
pub struct Derive {
    source: MadeOf,
    /// What it is made of besides, each on its own.
    others: Vec<MadeOf>,
    /// The scripts, and the one that is picked.
    pub browse: Browse,
    /// Whose settings these are, by its key.
    of: Option<String>,
    settings: Changed,
    range: Range,
    alias: String,
    /// Whether KPIs are made of all that is like the source.
    to_all: bool,
    /// Whether it is to be made as it is, without the button.
    enter: bool,
}

/// Where it drew its widgets.
#[derive(Clone, Debug)]
pub struct Geom {
    /// What it is made of.
    pub source: Rect,
    pub list: browse::Drawn,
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
/// How tall the list of the scripts and what is beside it are at most, and how much of the window's
/// height the rest of the dialog needs.
const BODY_H: f32 = 360.0;
const REST_H: f32 = 348.0;

impl Derive {
    /// For something, with only scripts of some kinds listed at first.
    pub fn new(source: MadeOf, kinds: &[ScriptKind]) -> Derive {
        Derive {
            source,
            others: Vec::new(),
            browse: Browse::new(kinds),
            of: None,
            settings: Changed::new(),
            range: Range::Whole,
            alias: String::new(),
            to_all: false,
            enter: false,
        }
    }

    /// The same for several, of which the first is the one whose series and times are offered.
    pub fn of(sources: Vec<MadeOf>, kinds: &[ScriptKind]) -> Option<Derive> {
        let mut sources = sources.into_iter();
        let first = Derive::new(sources.next()?, kinds);
        Some(Derive { others: sources.collect(), ..first })
    }

    /// Have the settings of the script that is picked: they are at its defaults if it is another one.
    fn follow(&mut self, app: &App) {
        if self.of == self.browse.picked {
            return;
        }
        let script = self.browse.picked.as_ref().and_then(|key| app.post.script(key));
        self.settings = script.map(|s| app.channels_for(self.source, s)).unwrap_or_default();
        self.range = Range::Whole;
        self.of.clone_from(&self.browse.picked);
    }

    /// Whether every entry of its lists of series has one.
    fn finished(&self, script: &Script) -> bool {
        let mut lists = script.settings.iter().filter(|s| s.kind == Kind::Channels);
        lists.all(|s| s.takes(self.settings.get(&s.name).unwrap_or(&s.default)))
    }

    fn order(&self) -> Option<Order> {
        Some(Order {
            source: self.source,
            script: self.browse.picked.clone()?,
            settings: self.settings.clone(),
            range: self.range,
            alias: self.alias.clone(),
        })
    }
}

/// The dialog, if it is open, over everything else.
pub fn dialog(ctx: &egui::Context, app: &mut App) {
    app.post.last.derive = None;
    let Some(mut draft) = app.post.derive.take() else { return };
    // Its file was closed while it was open.
    if !app.can_process(draft.source) {
        return;
    }
    let mut geom = Geom {
        source: Rect::NOTHING,
        list: browse::Drawn::default(),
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
    let height = (ctx.content_rect().height() - REST_H).clamp(120.0, BODY_H);
    let app_ref = &*app;
    let modal = carbon::modal(ctx, "start postprocessing", width, |ui| {
        carbon::modal_body(ui, tr!("post-start"), |ui| {
            geom.source = made_of(ui, app_ref, draft.source, &draft.others);
            ui.add_space(8.0);
            let all = app_ref.scripts_for(draft.source);
            draft.enter |= draft.browse.head(ui, &all, &mut geom.list).entered;
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let left = rect.with_max_x(rect.left() + browse::LIST_W);
            let mut list = ui.new_child(UiBuilder::new().max_rect(left).id_salt("scripts"));
            scripts(&mut list, app_ref, &mut draft, &mut geom, &mut acts);
            draft.follow(app_ref);
            let right = rect.with_min_x(left.right() + 24.0);
            let mut about = ui.new_child(UiBuilder::new().max_rect(right).id_salt("script"));
            about.set_clip_rect(right.expand(4.0).intersect(ui.clip_rect()));
            script(&mut about, app_ref, &mut draft, &mut geom);
        });
        let can = draft.browse.picked.as_ref().is_some_and(|key| {
            let script = app_ref.post.script(key);
            script.is_some_and(|script| script.error.is_none() && draft.finished(script))
        });
        let [cancel, add] = carbon::button_row(
            ui,
            width,
            [
                (Button::secondary(tr!("common-cancel")), true),
                (Button::primary(tr!("post-add")), can),
            ],
        );
        (geom.cancel, geom.add) = (cancel.rect, add.rect);
        if cancel.clicked() {
            answer = Some(false);
        }
        if add.clicked() || (std::mem::take(&mut draft.enter) && can) {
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
                    false => Action::AddOrders(app.orders_beside(&order, draft.others)),
                });
            }
        }
        Some(false) => {}
        None => app.post.derive = Some(draft),
    }
}

/// What something is made of, over all else: its name, what it is, and where it is from. It looks as
/// the row that is selected in the list of the series does. Of several the first is named.
fn made_of(ui: &mut Ui, app: &App, source: MadeOf, others: &[MadeOf]) -> Rect {
    const HIGH: f32 = 56.0;
    let t = carbon::of(ui);
    let size = vec2(ui.available_width(), HIGH);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, t.layer_selected_01);
    let mark = rect.with_max_x(rect.left() + crate::tree::MARK_W);
    ui.painter().rect_filled(mark, CornerRadius::ZERO, t.interactive);

    let what = match source {
        MadeOf::Series(_) => tr!("post-selected-series"),
        MadeOf::Group(..) => tr!("post-selected-group"),
        MadeOf::File(_) => tr!("post-selected-file"),
    };
    let (left, right) = (rect.left() + 16.0, rect.right() - 16.0);
    let line = |y: f32, name: &Name, font: egui::FontId, ink, right: f32| {
        let name = name.fitted(ui.ctx(), &font, right - left);
        let galley = ui.fonts_mut(|f| f.layout_job(name.job_on(&font, ink, t.layer_selected_01)));
        let wide = galley.size().x;
        carbon::paint_centred(ui.painter(), left, y, galley, 0.0, ink);
        left + wide
    };
    let label = carbon::sans(carbon::LABEL);
    let end = line(rect.top() + 16.0, &Name::plain(what), label.clone(), t.text_secondary, right);
    // Where it is from, at the right of what it is.
    let from = app.where_from(source);
    if !from.is_empty() {
        let room = right - end - 24.0;
        let from = Name::plain(from).fitted(ui.ctx(), &label, room);
        let galley = ui.fonts_mut(|f| f.layout_job(from.job(&label, t.text_helper)));
        let at = right - galley.size().x;
        carbon::paint_centred(ui.painter(), at, rect.top() + 16.0, galley, 0.0, t.text_helper);
    }
    let unit = source.series().and_then(|key| app.info(key)).map_or("", |s| s.unit.label());
    let mut name = app.source_name(source).with(&crate::units::in_brackets(unit));
    if !others.is_empty() {
        name = name.with(&format!(" +{}", others.len()));
    }
    line(rect.top() + 37.0, &name, carbon::semibold(16.0), t.text_primary, right);
    response.hint(name);
    rect
}

/// The scripts that take it, and the search over them.
fn scripts(ui: &mut Ui, app: &App, draft: &mut Derive, geom: &mut Geom, acts: &mut Vec<Action>) {
    match &app.post.registry {
        Registry::Unknown | Registry::Loading => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(carbon::spinner(ui, 16.0));
                ui.label(tr!("post-reading"));
            });
            return;
        }
        Registry::Failed(failure) => {
            carbon::notification(ui, Severity::Error, |ui| sentence(ui, &failure.text));
            return;
        }
        Registry::Loaded(_) => {}
    }
    let all = app.scripts_for(draft.source);
    if all.is_empty() {
        ui.label(none_of(app, draft.source, None));
        ui.add_space(8.0);
        let add = ui.add(Button::secondary(tr!("post-add-standard")));
        geom.list.scripts.push((tr!("post-add-standard").to_owned(), add.rect));
        if add.clicked() {
            acts.push(Action::AddStandard);
        }
        return;
    }
    let did = draft.browse.list(ui, &all, &mut geom.list);
    draft.enter |= did.entered;
}

/// What the script that is picked does, and what there is to set of it.
fn script(ui: &mut Ui, app: &App, draft: &mut Derive, geom: &mut Geom) {
    let picked = draft.browse.picked.as_ref().and_then(|key| app.post.script(key));
    let Some(s) = picked else { return };
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("derived script").show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        if !about(ui, s) {
            return;
        }
        ui.add_space(8.0);
        let salt = ("derive", draft.source);
        for setting in s.settings.iter() {
            let now = draft.settings.get(&setting.name).unwrap_or(&setting.default).clone();
            let of = Some(draft.source);
            let (rect, new) = field(ui, app, salt, of, setting, &now, &mut geom.options);
            geom.fields.push((setting.name.clone(), rect));
            if let Some(value) = new {
                set(&mut draft.settings, &setting.name, value, &setting.default);
            }
        }
        if app.can_be_limited(s.kind, draft.source) {
            let new = range_field(ui, app, salt, draft.source, draft.range, &mut geom.fields);
            draft.range = new.unwrap_or(draft.range);
        }
        geom.alias = alias_field(ui, &mut draft.alias);
        if let Some((text, hint)) = to_all(app, draft.source).filter(|_| s.kind == ScriptKind::Kpi)
        {
            ui.add_space(4.0);
            let tick = carbon::checkbox(ui, &mut draft.to_all, text);
            geom.to_all = Some(tick.rect);
            tick.hint(hint);
        }
        notes(ui, s);
    });
}

/// What the script says of itself besides what it does, such as how an expression is written.
fn notes(ui: &mut Ui, s: &Script) {
    if s.notes.is_empty() {
        return;
    }
    let t = carbon::of(ui);
    ui.add_space(12.0);
    ui.label(RichText::new(tr!("post-notes")).font(carbon::semibold(carbon::BODY)));
    for paragraph in s.notes.split("\n\n") {
        let text = RichText::new(paragraph).color(t.text_secondary);
        ui.add(egui::Label::new(text).wrap());
        ui.add_space(4.0);
    }
}

/// What a script is called and what it does; whether it can be used.
pub(super) fn about(ui: &mut Ui, s: &Script) -> bool {
    let t = carbon::of(ui);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        carbon::paint_icon(ui.painter(), rect, s.kind.icon(), s.kind.colour(t));
        if let Some(by) = &s.ai {
            carbon::ai_label(ui, carbon::AI_MINI, |ui| {
                let what = tr!("post-by-ai", script = s.name);
                crate::ai::label::explain(ui, &what, by);
            });
        }
        let name = RichText::new(s.name.as_str()).font(carbon::semibold(carbon::BODY));
        ui.add(egui::Label::new(name.color(s.kind.colour(t))).truncate());
    });
    if let Some(error) = &s.error {
        carbon::notification(ui, Severity::Error, |ui| sentence(ui, &error.text));
        return false;
    }
    if !s.description.is_empty() {
        sentence(ui, &s.description);
    }
    true
}

/// Another name for what is made.
pub(super) fn alias_field(ui: &mut Ui, alias: &mut String) -> Rect {
    ui.horizontal(|ui| {
        field_name(ui, tr!("common-alias"));
        let size = vec2(FIELD_W, 24.0);
        let field =
            carbon::text_field(ui, alias, "alias of what is made", tr!("tree-alias-none"), size);
        field.hint(tr!("tree-set-alias.hint")).rect
    })
    .inner
}

/// Keep what a setting is set to, unless that is its default.
fn set(settings: &mut Changed, name: &str, value: Value, default: &Value) {
    // An empty list of series is not what there is at first.
    if value == *default && !value.is_array() {
        settings.remove(name);
    } else {
        settings.insert(name.to_owned(), value);
    }
}
