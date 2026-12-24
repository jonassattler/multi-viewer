//! The chat, as it is in the panel at the right: what was said and done in it from the top down, and
//! under that what is written, the model, and what the AI may do unasked.
//!
//! What the AI does is never hidden: each tool it calls has a line that says what it does in the
//! words of the viewer, and that shows what it was given and what it returned when it is opened.
//!
//! It looks as Carbon for AI has it: the panel is lit from below, what the AI wants to do is on a
//! tile that is too and has the AI label, and what the viewer itself asks is on a plain card.

use std::hash::{DefaultHasher, Hash, Hasher};

use egui::{Align, Color32, CornerRadius, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2};
use serde_json::Value;

use super::chat::{Chat, Decision, Did, Entry, Note, Question, Stage, ASK};
use super::settings::Server;
use super::tools::{code::WRITE_SCRIPT, Kind};
use super::undo::Can;
use super::{markdown, setup, Act, AiSettings, Link, Saving};
use crate::app::App;
use crate::carbon::{self, Button, Dropdown, Hint, Icon, Severity, Size};
use crate::post::source::Source;

/// What the menus of what is open have, to ask something about it.
pub const ASK_AI: &str = "Ask AI About This";
pub const ASK_AI_HINT: &str = "Point at it in the AI Chat, and write what you want to know";

/// The panel's margins at the left and the right.
pub const MARGIN: f32 = 12.0;

/// Where its widgets were last frame, for the tests.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub setup: Option<setup::Drawn>,
    pub label: Option<Rect>,
    pub new: Option<Rect>,
    pub chats: Option<Rect>,
    pub settings: Option<Rect>,
    /// The chats in the list: their ids, where they are, and the buttons that delete them.
    pub listed: Vec<(String, Rect, Rect)>,
    pub input: Option<Rect>,
    /// What is written, the model and the button that sends it, all in one.
    pub prompt: Option<Rect>,
    /// What the user points at, by the buttons that take it away again.
    pub about: Vec<Rect>,
    pub send: Option<Rect>,
    pub model: Option<Rect>,
    /// The menu with what the user is asked before.
    pub approvals: Option<Rect>,
    /// In it "Ask before running code" and "Ask before changing the UI", while it is open.
    pub asks: Vec<Rect>,
    /// The lines of what it did.
    pub did: Vec<Rect>,
    pub allow: Option<Rect>,
    pub deny: Option<Rect>,
    pub options: Vec<Rect>,
    pub goes_on: Option<Rect>,
    /// The buttons that take back what was changed, or have it again, and what they are for.
    pub undo: Vec<(usize, Rect)>,
    /// The button that takes back more than was asked for, and the one that does not.
    pub sure: Option<[Rect; 2]>,
    /// "Save to Scripts…" of the drafts, by the entry that wrote each.
    pub save_as: Vec<(usize, Rect)>,
    /// What is entered for one: its name, its folder, "Save" and "Cancel".
    pub saving: Option<[Rect; 4]>,
    /// How far something is drawn over the right edge.
    pub over: f32,
}

pub fn show(ui: &mut Ui, app: &mut App) {
    // As wide as the user made it, whatever is in it.
    let full = ui.available_rect_before_wrap();
    let t = carbon::of(ui);
    let ground = full.expand2(Vec2::new(MARGIN, 0.0));
    carbon::ai_panel(ui.painter(), t, ground, t.chat_shell_background);
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(full).id_salt("chat"));
    carbon::on_chat(&mut inside);
    let mut drawn = Drawn::default();
    if app.settings.ai.server.is_none() || app.ai.setup.is_some() {
        head(&mut inside, app, &mut drawn);
        drawn.setup = Some(setup::show(&mut inside, app));
    } else {
        if app.ai.link == Link::Unset {
            app.ai_connect();
        }
        head(&mut inside, app, &mut drawn);
        if app.ai.chats.is_some() {
            chats(&mut inside, app, &mut drawn);
        } else {
            let bottom =
                egui::Panel::bottom("chat input").frame(egui::Frame::NONE).resizable(false);
            let bottom = bottom.show_separator_line(false);
            bottom.show(&mut inside, |ui| below(ui, app, &mut drawn));
            entries(&mut inside, app, &mut drawn);
        }
    }
    drawn.over = inside.min_rect().right() - full.right();
    app.ai.last = drawn;
    ui.advance_cursor_after_rect(full);
}

// --- the first line ----------------------------------------------------------------------------

fn head(ui: &mut Ui, app: &mut App, drawn: &mut Drawn) {
    let row = ui.available_rect_before_wrap().with_max_y(ui.cursor().top() + carbon::HEAD_H);
    carbon::head_line(ui, row.expand2(Vec2::new(MARGIN, 0.0)));
    let mut right = row.right() + MARGIN;
    let mut button = |ui: &mut Ui, icon: Icon, name: &str, hint: &str| {
        let rect = Rect::from_min_size(
            egui::pos2(right - carbon::HEAD_H, row.top()),
            Vec2::splat(carbon::HEAD_H),
        );
        right = rect.left();
        let response = carbon::icon_button_at(ui, rect, ui.scope_id().with(name), icon);
        (rect, response.hint(hint).clicked())
    };
    if app.settings.ai.server.is_some() {
        let (rect, clicked) =
            button(ui, Icon::Settings, "settings", "The server, its key, and chats");
        drawn.settings = Some(rect);
        if clicked {
            let open = app.ai.setup.is_none();
            app.ai.act(Act::Setup(open));
        }
        if app.ai.setup.is_none() {
            let (rect, clicked) = button(ui, Icon::Recent, "chats", "Earlier chats");
            drawn.chats = Some(rect);
            if clicked {
                let open = app.ai.chats.is_none();
                app.ai.act(Act::List(open));
            }
            let (rect, clicked) = button(ui, Icon::Add, "new", "New chat");
            drawn.new = Some(rect);
            if clicked {
                app.ai.act(Act::List(false));
                app.ai.act(Act::New);
            }
        }
    }
    // The label is at the right, before the buttons, as Carbon has it in what is an AI's as a whole.
    let middle = egui::pos2(right - 4.0 - carbon::AI_XS / 2.0, row.center().y);
    let label = Rect::from_center_size(middle, Vec2::splat(carbon::AI_XS));
    let title = app.ai.chat.as_ref().map(|c| c.head.title.as_str()).filter(|t| !t.is_empty());
    let title = title.filter(|_| app.ai.chats.is_none() && app.ai.setup.is_none());
    let title = title.unwrap_or("AI Chat").to_owned();
    let room = (label.left() - row.left() - 8.0).max(16.0);
    let font = carbon::semibold(16.0);
    let text = RichText::new(&title).font(font);
    let mut at = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row.with_max_x(row.left() + room))
            .layout(Layout::left_to_right(Align::Center)),
    );
    at.add(egui::Label::new(text).truncate());
    let model = app.ai.model(&app.settings.ai).map(|m| m.label().to_owned());
    let server = app.settings.ai.server.as_ref();
    carbon::ai_label_at(ui, label, ui.scope_id().with("ai label"), |ui| {
        about(ui, model.as_deref(), server);
    });
    drawn.label = Some(label);
    ui.advance_cursor_after_rect(row);
}

/// What the label of the chat says.
fn about(ui: &mut Ui, model: Option<&str>, server: Option<&Server>) {
    let says = "A language model answers here. It looks at your files and works the viewer with \
                tools, and each one it uses has a line in the chat. It can be wrong: check what \
                matters.";
    let place = server.map(Server::place).filter(|h| !h.is_empty());
    let goes = place.map(|h| {
        let goes = if h == super::settings::HERE { "stays on" } else { "goes to" };
        format!("What you write, and what it looks at to answer, {goes} {h}.")
    });
    let says: Vec<&str> = std::iter::once(says).chain(goes.as_deref()).collect();
    explained(ui, "AI Chat", &says, model);
    if let Some(name) = server.map(|s| s.name.trim()).filter(|name| !name.is_empty()) {
        fact(ui, "Connection", name);
    }
}

/// The popover of a label in the chat: what it is about, what is to be known, and the model.
fn explained(ui: &mut Ui, title: &str, says: &[&str], model: Option<&str>) {
    let t = carbon::of(ui);
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.label(RichText::new("AI Explained").size(carbon::LABEL).color(t.text_secondary));
    ui.label(RichText::new(title).font(carbon::sans(carbon::HEADING)));
    for says in says {
        ui.add_space(8.0);
        ui.label(*says);
    }
    if let Some(model) = model {
        fact(ui, "Model", model);
    }
}

fn fact(ui: &mut Ui, what: &str, is: &str) {
    ui.add_space(12.0);
    let t = carbon::of(ui);
    ui.label(RichText::new(what).size(carbon::LABEL).color(t.text_secondary));
    ui.label(RichText::new(is).font(carbon::semibold(carbon::BODY)));
}

// --- the chats that are kept -------------------------------------------------------------------

fn chats(ui: &mut Ui, app: &mut App, drawn: &mut Drawn) {
    let all = app.ai.chats.clone().unwrap_or_default();
    let mut acts = Vec::new();
    let mut deleting = app.ai.deleting.clone();
    egui::ScrollArea::vertical().id_salt("chats").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(8.0);
        if all.is_empty() {
            let text = match app.settings.ai.keep_chats {
                true => "There are no earlier chats.",
                false => {
                    "There are no earlier chats: they are not kept, as is set in the settings \
                          of the chat."
                }
            };
            ui.label(RichText::new(text).color(carbon::of(ui).text_secondary));
        }
        for head in &all {
            let t = carbon::of(ui);
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 48.0), Sense::hover());
            let trash = Rect::from_center_size(
                egui::pos2(rect.right() - 16.0, rect.center().y),
                Vec2::splat(32.0),
            );
            if deleting.as_ref() == Some(&head.id) {
                let mut row = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(Layout::left_to_right(Align::Center)),
                );
                row.label("Delete this chat?");
                let delete = row.add(Button::danger("Delete"));
                let hint = "With the scripts it wrote that you did not save";
                if delete.clone().hint(hint).clicked() {
                    acts.push(Act::Delete(head.id.clone()));
                }
                if row.add(Button::ghost("Cancel")).clicked() {
                    deleting = None;
                }
                drawn.listed.push((head.id.clone(), rect, delete.rect));
                continue;
            }
            let id = ui.scope_id().with(&head.id);
            let open = ui.interact(rect.with_max_x(trash.left()), id, Sense::click());
            let here = app.ai.chat.as_ref().is_some_and(|c| c.head.id == head.id);
            let fill = match (here, open.hovered()) {
                (true, _) => t.layer_selected_01,
                (_, true) => t.background_hover,
                _ => Color32::TRANSPARENT,
            };
            ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
            let line = Stroke::new(1.0, t.border_subtle_01);
            ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, line);
            let inner = rect.with_max_x(trash.left()).shrink2(Vec2::new(8.0, 5.0));
            let mut row = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            row.spacing_mut().item_spacing.y = 1.0;
            let says = |text: RichText| egui::Label::new(text).truncate().selectable(false);
            row.add(says(RichText::new(&head.title)));
            let when =
                tsmodel::meta::format_utc_ns(head.changed.saturating_mul(1_000_000_000) as i64);
            let when: String = when.chars().take(16).collect();
            let when = format!("{} UTC", when.replace('T', " "));
            row.add(says(RichText::new(when).size(carbon::LABEL).color(t.text_helper)));
            if open.clicked() {
                acts.push(if here { Act::List(false) } else { Act::Open(head.id.clone()) });
            }
            let gone = carbon::danger_icon_button_at(ui, trash, id.with("delete"), Icon::TrashCan);
            if gone.hint("Delete this chat…").clicked() {
                deleting = Some(head.id.clone());
            }
            drawn.listed.push((head.id.clone(), rect, trash));
        }
    });
    app.ai.deleting = deleting;
    acts.into_iter().for_each(|act| app.ai.act(act));
}

// --- what was said and done --------------------------------------------------------------------

/// What an entry's height depends on, besides what was opened in it: also on what is `under` it.
fn stamp(entry: &Entry, width: f32, under: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    match entry {
        Entry::User { text, about } => (0, text.len(), about.len()).hash(&mut h),
        Entry::Thought(text) => (1, text.len()).hash(&mut h),
        Entry::Said(text) => (2, text.len()).hash(&mut h),
        Entry::Did(did) => {
            (3, did.stage as u8, did.returned.len(), did.says.len(), &did.saved).hash(&mut h);
        }
        Entry::Note(note) => (4, note.text.len(), note.goes_on).hash(&mut h),
    }
    (width as u32, under).hash(&mut h);
    h.finish()
}

fn entries(ui: &mut Ui, app: &mut App, drawn: &mut Drawn) {
    let Some(chat) = app.ai.chat.take() else { return hello(ui, app) };
    let mut acts = Vec::new();
    let area = egui::ScrollArea::vertical()
        .id_salt(("entries", &chat.head.id))
        .auto_shrink(false)
        .stick_to_bottom(true);
    area.show_viewport(ui, |ui, seen| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // Beside the scroll bar, not under it.
        ui.set_max_width(ui.available_width() - 6.0);
        let (width, top) = (ui.available_width(), ui.cursor().top());
        app.ai.heights.truncate(chat.entries.len());
        ui.add_space(12.0);
        for (i, entry) in chat.entries.iter().enumerate() {
            // What was changed for something the user said is taken back at the end of all that
            // followed.
            let ends = matches!(chat.entries.get(i + 1), None | Some(Entry::User { .. }));
            let undo = chat.said_before(i + 1).filter(|_| ends && !chat.at_work());
            let undo = undo.and_then(|at| Some((at, chat.turns.can(at)?)));
            let asks = undo.is_some_and(|(at, _)| chat.undoes == Some(at));
            let draft = chat.unsaved(i);
            let saving = app.ai.saving.clone().filter(|s| s.entry == i && draft.is_some());
            let under = (undo.map(|(_, can)| can as u8), asks, draft.is_some());
            let form = saving.as_ref().map(|s| s.wrong.as_ref().map_or(0, String::len));
            let is = stamp(entry, width, (under, form));
            let from = ui.cursor().top();
            // What is out of sight only takes its room: a long chat costs no more than a short one.
            if let Some((tall, _)) = app.ai.heights.get(i).filter(|(_, was)| *was == is) {
                let at = from - top;
                if at + tall < seen.min.y - 200.0 || at > seen.max.y + 200.0 {
                    ui.allocate_exact_size(Vec2::new(width, *tall), Sense::hover());
                    continue;
                }
            }
            // What is opened in one chat is not in another.
            ui.push_id((&chat.head.id, i), |ui| {
                ui.set_width(width);
                let last = i + 1 == chat.entries.len();
                self::entry(ui, app, &chat, entry, last, &mut acts, drawn);
                match saving {
                    Some(saving) => app.ai.saving = Some(save(ui, app, saving, &mut acts, drawn)),
                    None if draft.is_some() => save_as(ui, i, &mut acts, drawn),
                    None => {}
                }
                if let Some((at, can)) = undo {
                    self::undo(ui, at, can, asks, &mut acts, drawn);
                }
            });
            let tall = ui.cursor().top() - from;
            // All before it have one: they were drawn before it.
            match app.ai.heights.get_mut(i) {
                Some(kept) => *kept = (tall, is),
                None => app.ai.heights.push((tall, is)),
            }
        }
        if chat.at_work() {
            doing(ui, &chat);
        }
        ui.add_space(12.0);
    });
    app.ai.chat = Some(chat);
    acts.into_iter().for_each(|act| app.ai.act(act));
}

/// Carbon's `heading-04`.
const GREETING: f32 = 28.0;

/// What is there before anything was said.
fn hello(ui: &mut Ui, app: &mut App) {
    let t = carbon::of(ui);
    ui.spacing_mut().item_spacing.y = 8.0;
    ui.add_space(24.0);
    ui.label(RichText::new("Ask about your data").font(carbon::sans(GREETING)));
    ui.label(
        RichText::new(
            "It can look at the files that are open, plot, mark and derive for you, and write \
             scripts where none fits.",
        )
        .color(t.text_secondary),
    );
    ui.add_space(16.0);
    // What can be asked of what is open; a click writes it, to be changed and sent.
    let series = match app.selection {
        crate::app::Selection::Series(key) => app.series_name(key).without_ai().to_string(),
        _ => "…".to_owned(),
    };
    let asks = [
        "What is in the files that are open?".to_owned(),
        format!("Where are large values in {series}?"),
        format!("Compare {series} with …"),
    ];
    for ask in asks {
        if carbon::chat_button(ui, &ask).clicked() {
            app.ai.input = ask;
            ui.ctx().memory_mut(|m| m.request_focus(input_id()));
        }
    }
}

fn entry(
    ui: &mut Ui,
    app: &App,
    chat: &Chat,
    entry: &Entry,
    last: bool,
    acts: &mut Vec<Act>,
    drawn: &mut Drawn,
) {
    match entry {
        Entry::User { text, about } => said_by_user(ui, text, about),
        Entry::Said(text) => {
            markdown::show(ui, text);
            ui.add_space(12.0);
        }
        Entry::Thought(text) => {
            let now = last && chat.at_work();
            let name = if now { "Thinking" } else { "Thought" };
            let (rect, open) = line(ui, None, name, false);
            if now {
                carbon::processing(ui, state_at(rect).expand(8.0));
            }
            if open {
                opened(ui, |ui| {
                    let text = RichText::new(text).color(carbon::of(ui).text_secondary);
                    ui.add(egui::Label::new(text).wrap().selectable(true));
                });
            }
            ui.add_space(4.0);
        }
        Entry::Did(did) if did.stage == Stage::Asks => {
            match did.question() {
                Some(question) => asked(ui, app, &question, acts, drawn),
                None => card(ui, app, did, acts, drawn),
            }
            ui.add_space(12.0);
        }
        Entry::Did(did) => {
            self::did(ui, did, drawn);
            ui.add_space(4.0);
        }
        Entry::Note(note) => {
            self::note(ui, note, last && !chat.at_work(), acts, drawn);
            ui.add_space(12.0);
        }
    }
}

fn said_by_user(ui: &mut Ui, text: &str, about: &[String]) {
    let t = carbon::of(ui);
    let width = ui.available_width();
    ui.add_space(8.0);
    // To the right, and never as wide as what the model says.
    let most = width - 32.0;
    let ink = t.chat_bubble_user_text;
    let job = egui::text::LayoutJob::simple(
        text.to_owned(),
        carbon::sans(carbon::BODY),
        ink,
        most - 24.0,
    );
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let mut size = galley.size() + Vec2::new(24.0, 16.0);
    let chips = about.join(" · ");
    let chips = (!chips.is_empty()).then(|| {
        let font = carbon::sans(carbon::LABEL);
        let job = egui::text::LayoutJob::simple(chips, font, t.text_secondary, most - 24.0);
        ui.fonts_mut(|f| f.layout_job(job))
    });
    if let Some(chips) = &chips {
        size.x = size.x.max(chips.size().x + 24.0);
        size.y += chips.size().y + 4.0;
    }
    let (row, _) = ui.allocate_exact_size(Vec2::new(width, size.y), Sense::hover());
    let bubble = Rect::from_min_max(egui::pos2(row.right() - size.x, row.top()), row.max);
    // Its square corner is at the side of the one who said it.
    let round = CornerRadius { nw: 8, ne: 0, sw: 8, se: 8 };
    ui.painter().rect_filled(bubble, round, t.chat_bubble_user);
    let mut at = bubble.min + Vec2::new(12.0, 8.0);
    if let Some(chips) = chips {
        let down = chips.size().y + 4.0;
        ui.painter().galley(at, chips, t.text_secondary);
        at.y += down;
    }
    // Beside the row that was taken for it, or what comes next would begin inside of it.
    let rect = Rect::from_min_size(at, galley.size());
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    inside.add(egui::Label::new(galley).selectable(true));
    ui.add_space(12.0);
}

const LINE_H: f32 = 24.0;

/// Where in a line it says how it stands: at the right, as in Carbon's steps of a chat.
fn state_at(line: Rect) -> Rect {
    let at = egui::pos2(line.right() - 12.0, line.top() + LINE_H / 2.0);
    Rect::from_center_size(at, Vec2::splat(16.0))
}

/// A line that is opened by a click: which way it is, an icon if it has one, and what it says. Where
/// it is, and whether it is open.
fn line(ui: &mut Ui, icon: Option<(Icon, Color32)>, says: &str, bad: bool) -> (Rect, bool) {
    let t = carbon::of(ui);
    let id = ui.scope_id().with("open");
    let mut open = ui.data(|d| d.get_temp(id)).unwrap_or(false);
    let width = ui.available_width();
    let ink = if bad { t.text_error } else { t.text_secondary };
    let font = carbon::sans(carbon::BODY);
    let text = if icon.is_some() { 44.0 } else { 24.0 };
    let job = egui::text::LayoutJob::simple(says.to_owned(), font, ink, width - text - 28.0);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let tall = (galley.size().y + 6.0).max(LINE_H);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, tall), Sense::click());
    if response.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if response.hovered() {
        ui.painter().rect_filled(rect, 2.0, t.background_hover);
    }
    if response.has_focus() {
        carbon::focus_ring(ui.painter(), t, rect, false);
    }
    let middle = rect.top() + LINE_H / 2.0;
    let turn = if open { std::f32::consts::PI } else { 0.0 };
    let chevron = egui::pos2(rect.left() + 10.0, middle);
    carbon::paint_chevron(ui.painter(), chevron, turn, t.icon_secondary);
    if let Some((icon, ink)) = icon {
        let at = egui::pos2(rect.left() + 32.0, middle);
        let at = Rect::from_center_size(at, Vec2::splat(16.0));
        carbon::paint_icon(ui.painter(), at, icon, ink);
    }
    let at = egui::pos2(rect.left() + text, rect.top() + 3.0);
    ui.painter().galley(at, galley, ink);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, says)
    });
    (rect, open)
}

/// What is in such a line, under it.
fn opened(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let margin = Margin { left: 24, right: 0, top: 4, bottom: 8 };
    egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.set_width(ui.available_width());
        add(ui);
    });
}

pub(super) fn icon_of(kind: Kind) -> Icon {
    match kind {
        Kind::Read => Icon::Search,
        Kind::Ui => Icon::Pointer,
        Kind::Code => Icon::Code,
        Kind::Talk => Icon::Book,
    }
}

fn did(ui: &mut Ui, did: &Did, drawn: &mut Drawn) {
    let t = carbon::of(ui);
    let icon = Some((icon_of(did.kind), t.icon_secondary));
    let after = match did.stage {
        Stage::Denied => " · not allowed".to_owned(),
        Stage::Stopped => " · stopped".to_owned(),
        Stage::Waits => " · waits".to_owned(),
        // What the user answered.
        Stage::Done if did.tool == ASK => format!(" · {}", did.returned),
        _ => String::new(),
    };
    let (rect, open) = line(ui, icon, &format!("{}{after}", did.says), did.stage == Stage::Failed);
    let state = state_at(rect);
    match did.stage {
        Stage::Runs => carbon::spinner(ui, 16.0).paint_at(ui, state),
        Stage::Failed => {
            let (colour, icon, inner) = Severity::Error.look(t);
            carbon::paint_filled(ui.painter(), state, icon, colour, inner);
        }
        Stage::Denied | Stage::Stopped => {
            carbon::paint_icon(ui.painter(), state, Icon::Close, t.icon_secondary);
        }
        _ => {}
    }
    drawn.did.push(rect);
    if let Some(script) = &did.saved {
        let text = format!("Saved as {script}");
        opened(ui, |ui| _ = carbon::helper(ui, text));
    }
    // What it saw the user sees as well.
    for picture in &did.pictures {
        opened(ui, |ui| shown(ui, picture));
    }
    if open {
        opened(ui, |ui| {
            given(ui, did);
            if !did.returned.is_empty() {
                let name = if did.stage == Stage::Failed { "What went wrong" } else { "Returned" };
                ui.label(carbon::key(ui, name));
                let text = pretty(&did.returned);
                Source::of_text(text).show(ui, "returned", 280.0, true);
            }
        });
    }
}

/// What a tool was called with: programs as they are, and the rest by name.
fn given(ui: &mut Ui, did: &Did) {
    ui.label(carbon::key(ui, format!("Tool: {}", did.tool)));
    let Some(input) = did.input.as_object().filter(|input| !input.is_empty()) else { return };
    for (name, v) in input {
        match v {
            Value::String(text) if text.contains('\n') => {
                ui.label(carbon::key(ui, name));
                Source::of_text(text.clone()).show(ui, name, 280.0, true);
            }
            v => {
                let v = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
                ui.add(egui::Label::new(format!("{name}: {v}")).wrap().selectable(true));
            }
        }
    }
}

fn pretty(text: &str) -> String {
    let value: Option<Value> =
        Some(text).filter(|t| t.starts_with(['{', '['])).and_then(|t| serde_json::from_str(t).ok());
    value.and_then(|v| serde_json::to_string_pretty(&v).ok()).unwrap_or_else(|| text.to_owned())
}

/// A picture that was given to the model.
fn shown(ui: &mut Ui, png: &[u8]) {
    let id = egui::Id::unique(("picture of the chat", png.as_ptr() as usize, png.len()));
    let kept: Option<egui::TextureHandle> = ui.data(|d| d.get_temp(id));
    let texture = kept.or_else(|| {
        let image = image::load_from_memory(png).ok()?.into_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        let texture = ui.ctx().load_texture("picture of the chat", image, Default::default());
        ui.data_mut(|d| d.insert_temp(id, texture.clone()));
        Some(texture)
    });
    if let Some(texture) = texture {
        ui.add(egui::Image::new(&texture).max_width(ui.available_width()));
    }
}

/// The tile of what the AI wants to do or to know. Its label is at the upper right, and says who is
/// behind it and `what` that means.
fn ai_asks(ui: &mut Ui, app: &App, title: &str, what: &str, add: impl FnOnce(&mut Ui)) {
    carbon::ai_tile(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let size = Vec2::new(ui.available_width(), carbon::AI_XS);
        let (row, _) = ui.allocate_exact_size(size, Sense::hover());
        let label = row.with_min_x(row.right() - carbon::AI_XS);
        let model = app.ai.model(&app.settings.ai).map(|m| m.label().to_owned());
        carbon::ai_label_at(ui, label, ui.scope_id().with("ai label"), |ui| {
            explained(ui, title, &[what], model.as_deref());
        });
        let mut at = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row.with_max_x(label.left() - 8.0))
                .layout(Layout::left_to_right(Align::Center)),
        );
        let title = RichText::new(title).font(carbon::semibold(carbon::BODY));
        at.add(egui::Label::new(title).truncate());
        add(ui);
    });
}

/// The card of what the viewer itself asks, which is no AI's.
fn viewer_asks(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    carbon::card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(RichText::new(title).font(carbon::semibold(carbon::BODY)));
        add(ui);
    });
}

/// What the AI wants to do, for the user to allow or not.
fn card(ui: &mut Ui, app: &App, did: &Did, acts: &mut Vec<Act>, drawn: &mut Drawn) {
    let title = match did.kind {
        Kind::Code if did.tool == WRITE_SCRIPT => "Use this script?",
        Kind::Code if did.tool.starts_with("my_") => "Run your tool?",
        Kind::Code => "Run this code?",
        Kind::Talk => "Write this down?",
        _ => "Allow this?",
    };
    let what = match did.kind {
        Kind::Code if did.tool == WRITE_SCRIPT => {
            "A language model wrote this script. It is not used before you allow it, and what it \
             makes has the AI label."
        }
        Kind::Code if did.tool.starts_with("my_") => {
            "A language model wants to run this tool of yours, with what it wrote here. Nothing \
             runs before you allow it."
        }
        Kind::Code => "A language model wrote this code. Nothing of it runs before you allow it.",
        Kind::Talk => {
            "A language model wrote this text. It is not kept before you allow it, and later chats \
             can read it then."
        }
        _ => "A language model wants to do this. Nothing changes before you allow it.",
    };
    ai_asks(ui, app, title, what, |ui| {
        ui.add(egui::Label::new(&did.says).wrap());
        given(ui, did);
        if did.kind == Kind::Code {
            carbon::helper(
                ui,
                "It runs with your rights, and can read, change and send whatever you can. Read it \
                 first.",
            );
        }
        ui.horizontal(|ui| {
            let allow = ui.add(Button::primary("Allow"));
            if allow.clicked() {
                acts.push(Act::Decide(Decision::Allow));
            }
            let deny = ui.add(Button::secondary("Do Not Allow"));
            if deny.clicked() {
                acts.push(Act::Decide(Decision::Deny(String::new())));
            }
            (drawn.allow, drawn.deny) = (Some(allow.rect), Some(deny.rect));
        });
        carbon::helper(ui, "Or write below what it should do instead");
    });
}

/// What the AI asks.
fn asked(ui: &mut Ui, app: &App, question: &Question, acts: &mut Vec<Act>, drawn: &mut Drawn) {
    let what =
        "A language model needs to know this to go on. It gets what you answer, and nothing \
                else.";
    ai_asks(ui, app, "The AI asks", what, |ui| {
        markdown::show(ui, &question.text);
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        for option in &question.options {
            if question.several {
                let mut on = app.ai.picked.contains(option);
                let response = carbon::checkbox(ui, &mut on, option.as_str());
                if response.changed() {
                    acts.push(Act::PickOption(option.clone()));
                }
                drawn.options.push(response.rect);
            } else {
                let response = carbon::chat_button(ui, option);
                if response.clicked() {
                    acts.push(Act::Decide(Decision::Answer(option.clone())));
                }
                drawn.options.push(response.rect);
            }
        }
        if question.several {
            let any = !app.ai.picked.is_empty();
            let answer = ui.add_enabled(any, Button::primary("Answer"));
            if answer.clicked() {
                acts.push(Act::Decide(Decision::Answer(app.ai.picked.join(", "))));
            }
            drawn.allow = Some(answer.rect);
        }
        let or = if question.options.is_empty() {
            "Write the answer below"
        } else {
            "Or write an answer below"
        };
        carbon::helper(ui, or);
    });
}

/// What the AI wrote is a draft, until the user has it among their scripts.
fn save_as(ui: &mut Ui, entry: usize, acts: &mut Vec<Act>, drawn: &mut Drawn) {
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        let button = Button::ghost("Save to Scripts…").size(Size::Sm).icon(Icon::Save);
        let hint =
            "It is a draft, and goes with this chat when that is deleted. Saved, it is among \
                    your own scripts";
        let button = ui.add(button).hint(hint);
        if button.clicked() {
            acts.push(Act::SaveAs(Some(entry)));
        }
        drawn.save_as.push((entry, button.rect));
    });
    ui.add_space(4.0);
}

/// Where the draft is to be saved. What is entered then.
fn save(
    ui: &mut Ui,
    app: &App,
    mut saving: Saving,
    acts: &mut Vec<Act>,
    drawn: &mut Drawn,
) -> Saving {
    let kind = crate::post::bare(&saving.draft).split('/').next().unwrap_or_default().to_owned();
    viewer_asks(ui, "Save to Scripts", |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let size = Vec2::new(ui.available_width(), 32.0);
        ui.label(carbon::key(ui, "Name of the file"));
        let name = carbon::text_field(ui, &mut saving.name, "save as name", "", size);
        ui.add_space(4.0);
        ui.label(carbon::key(ui, format!("Folder in {kind}")));
        let folder = carbon::text_field(ui, &mut saving.folder, "save as folder", "None", size);
        // Those there are, to be picked.
        let of = |s: &&crate::post::Script| s.kind.folder() == kind && !s.is_draft();
        let folders = app.post.scripts().iter().filter(of).map(|s| s.folders().join("/"));
        let folders: std::collections::BTreeSet<String> =
            folders.filter(|f| !f.is_empty()).collect();
        if !folders.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for folder in folders.iter().take(12) {
                    let ink = carbon::of(ui).link_primary;
                    let text = RichText::new(folder).size(carbon::LABEL).color(ink);
                    let label = egui::Label::new(text).sense(Sense::click()).selectable(false);
                    if ui.add(label).clicked() {
                        saving.folder.clone_from(folder);
                    }
                }
            });
        }
        if let Some(wrong) = &saving.wrong {
            let text = RichText::new(wrong).color(carbon::of(ui).text_error);
            ui.add(egui::Label::new(text).wrap());
        }
        carbon::helper(
            ui,
            "It keeps its AI label. Once you have checked it, take that away under Options > Post \
             Processing.",
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let can = !saving.name.trim().is_empty();
            let save = ui.add_enabled(can, Button::primary("Save"));
            let enter = (name.lost_focus() || folder.lost_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if save.clicked() || (enter && can) {
                acts.push(Act::Save);
            }
            let cancel = ui.add(Button::secondary("Cancel"));
            if cancel.clicked() {
                acts.push(Act::SaveAs(None));
            }
            drawn.saving = Some([name.rect, folder.rect, save.rect, cancel.rect]);
        });
    });
    ui.add_space(12.0);
    saving
}

/// What was changed of what is seen can be taken back, and had again.
fn undo(ui: &mut Ui, at: usize, can: Can, asks: bool, acts: &mut Vec<Act>, drawn: &mut Drawn) {
    if asks {
        let title =
            if can == Can::Undo { "Undo more than this?" } else { "Lose what was changed since?" };
        viewer_asks(ui, title, |ui| {
            let text =
                "Plots, the map or what was derived were changed since. That is taken back as \
                        well.";
            ui.add(egui::Label::new(text).wrap());
            ui.horizontal(|ui| {
                let all =
                    ui.add(Button::primary(if can == Can::Undo { "Undo All" } else { "Redo" }));
                if all.clicked() {
                    acts.push(Act::Undo(at, true));
                }
                let none = ui.add(Button::secondary("Cancel"));
                if none.clicked() {
                    acts.push(Act::KeepChanges);
                }
                drawn.sure = Some([all.rect, none.rect]);
            });
        });
        ui.add_space(12.0);
        return;
    }
    ui.horizontal(|ui| {
        let (name, hint) = match can {
            Can::Undo => (
                "Undo Changes",
                "Have the plots, the map and what was derived as they were before. Files stay open \
                 or closed as they are",
            ),
            Can::Redo => ("Redo", "Have what the AI changed again"),
            Can::Nothing => ("", ""),
        };
        if can != Can::Undo {
            carbon::helper(ui, "Undone");
        }
        if !name.is_empty() {
            let button = Button::ghost(name).size(Size::Sm);
            let button = if can == Can::Undo { button.icon(Icon::Undo) } else { button };
            let button = ui.add(button).hint(hint);
            if button.clicked() {
                acts.push(Act::Undo(at, false));
            }
            drawn.undo.push((at, button.rect));
        }
    });
    ui.add_space(12.0);
}

fn note(ui: &mut Ui, note: &Note, last: bool, acts: &mut Vec<Act>, drawn: &mut Drawn) {
    if note.error {
        carbon::notification(ui, Severity::Error, |ui| ui.add(egui::Label::new(&note.text).wrap()));
    } else if note.detail.is_empty() {
        carbon::helper(ui, &note.text);
    } else {
        let info = Some((Icon::Information, carbon::of(ui).icon_secondary));
        if line(ui, info, &note.text, false).1 {
            opened(ui, |ui| markdown::show(ui, &note.detail));
        }
    }
    if let Some(name) = note.goes_on.filter(|_| last) {
        ui.add_space(8.0);
        let button = ui.add(Button::secondary(name));
        if button.clicked() {
            acts.push(Act::GoOn);
        }
        drawn.goes_on = Some(button.rect);
    }
}

/// What goes on while there is nothing else to see of it.
fn doing(ui: &mut Ui, chat: &Chat) {
    let kind = |tool: &String| super::tools::tool(tool).map(|t| t.kind);
    let prepares = chat.preparing.as_ref().filter(|_| chat.waits.is_none()).and_then(kind);
    let writes_code = prepares == Some(Kind::Code);
    let text = match (&chat.waits, &chat.preparing, chat.entries.last()) {
        (Some(waits), ..) => waits.clone(),
        (_, Some(tool), _) if tool == ASK => "Is about to ask something".to_owned(),
        (_, Some(_), _) if writes_code => "Is writing code".to_owned(),
        (_, Some(_), _) => "Is about to use a tool".to_owned(),
        (_, _, Some(Entry::Did(did))) if !did.stage.is_over() => return,
        (_, _, Some(Entry::Said(_) | Entry::Thought(_))) => return,
        _ => "Waits for the model".to_owned(),
    };
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
    carbon::processing(ui, rect.with_max_x(rect.left() + 32.0));
    let beside = rect.with_min_x(rect.left() + 36.0).with_min_y(rect.top() + 7.0);
    let mut at = ui.new_child(egui::UiBuilder::new().max_rect(beside));
    let text = RichText::new(text).color(carbon::of(ui).text_secondary);
    at.add(egui::Label::new(text).wrap());
    ui.advance_cursor_after_rect(rect.union(at.min_rect()));
    // The place of what is being written.
    if writes_code {
        ui.add_space(4.0);
        carbon::ai_skeleton(ui, width);
    }
}

// --- what is written ---------------------------------------------------------------------------

/// Its text edit is the same whatever is around it, or it would lose its focus.
pub fn input_id() -> egui::Id {
    egui::Id::unique("what is written in the chat")
}

/// So many lines of it are seen at the most.
const LINES: f32 = 9.0;

fn below(ui: &mut Ui, app: &mut App, drawn: &mut Drawn) {
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.add_space(4.0);
    // Said only where it has a name: the address is in the settings of the chat.
    let server = app.settings.ai.server.as_ref().map(|s| s.name.trim());
    let to = server.filter(|name| !name.is_empty()).map(|name| format!(" to {name}"));
    let to = to.unwrap_or_default();
    match &app.ai.link {
        Link::Failed(why) => {
            let why = why.clone();
            carbon::notification(ui, Severity::Error, |ui| {
                ui.add(egui::Label::new(format!("There is no connection{to}. {why}")).wrap());
                ui.horizontal(|ui| {
                    if ui.add(Button::ghost("Try Again")).clicked() {
                        app.ai.act(Act::Connect);
                    }
                    if ui.add(Button::ghost("Settings")).clicked() {
                        app.ai.act(Act::Setup(true));
                    }
                });
            });
        }
        Link::Connecting => {
            ui.horizontal(|ui| {
                ui.add(carbon::spinner(ui, 16.0));
                ui.label(format!("Connecting{to}"));
            });
        }
        _ => {}
    }
    let asks = app.ai.chat.as_ref().and_then(|c| c.asking()).map(|did| did.tool == ASK);
    prompt(ui, app, asks, drawn);
    ui.add_space(MARGIN);
}

/// What the user is asked before: a menu beside the model, which says it while it is closed too.
fn approvals(ui: &mut Ui, app: &mut App, width: f32, drawn: &mut Drawn) {
    let set = &mut app.settings.ai;
    let says = says_what_it_asks(set);
    let wide = Dropdown::inline_width(ui, says, 8.0, carbon::BODY).min(width);
    let list = Dropdown::new("what is asked before", says).width(wide).height(SEND).inline();
    let mut boxes = Vec::new();
    let field = list.several().list(Vec2::new(272.0, 240.0)).show(ui, |ui| {
        ui.add_space(8.0);
        carbon::in_menu(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.spacing_mut().interact_size.y = 24.0;
            let code = carbon::checkbox(ui, &mut set.ask_code, "Ask before running code").hint(
                "Python that the AI writes, and your own tools, only run once you allowed it",
            );
            let view = carbon::checkbox(ui, &mut set.ask_ui, "Ask before changing the UI")
                .hint("Plots, tabs, scripts and settings only change once you allowed it");
            boxes = vec![code.rect, view.rect];
            ui.add_space(4.0);
            // Not stretched from edge to edge, as the lines of a menu are.
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                carbon::helper(
                    ui,
                    "It always asks before it opens or closes a file, and before it writes \
                     something down for later chats.",
                );
            });
        });
        ui.add_space(8.0);
    });
    drawn.asks = boxes;
    drawn.approvals = Some(field.hint("What the AI has to ask you before it does it").rect);
}

fn says_what_it_asks(set: &AiSettings) -> &'static str {
    match (set.ask_code, set.ask_ui) {
        (true, true) => "Asks before both",
        (true, false) => "Asks before code",
        (false, true) => "Asks before UI",
        (false, false) => "Does not ask",
    }
}

/// How large the button is that sends what is written.
const SEND: f32 = 32.0;

/// Carbon's prompt line: what is written, and under it in the same field the model and the button
/// that sends it. While something is written there it floats a little.
fn prompt(ui: &mut Ui, app: &mut App, asks: Option<bool>, drawn: &mut Drawn) {
    let t = carbon::of(ui);
    let focus = ui.memory(|m| m.has_focus(input_id()));
    let colour = if focus { t.ai_drop_shadow } else { Color32::TRANSPARENT };
    let shadow = egui::Shadow { offset: [0, 4], blur: 8, spread: 0, color: colour };
    let frame = egui::Frame::new()
        .fill(t.chat_prompt_background)
        .corner_radius(carbon::AI_ROUND)
        .shadow(shadow)
        .inner_margin(Margin::same(4));
    // A click beside the text is one into it.
    let id = ui.scope_id().with("prompt");
    let last = ui.data(|d| d.get_temp(id)).unwrap_or(Rect::NOTHING);
    if ui.interact(last, id, Sense::click()).clicked() {
        app.ai.focus = true;
    }
    let shown = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        pointed_at(ui, app, drawn);
        let enter = write(ui, app, asks, drawn);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let full = app.ai.chat.as_ref().and_then(Chat::filled).filter(|part| *part >= 0.01);
            let room = SEND + 4.0 + if full.is_some() { 40.0 } else { 0.0 };
            let says = says_what_it_asks(&app.settings.ai);
            let asked = Dropdown::inline_width(ui, says, 8.0, carbon::BODY) + 4.0;
            models(ui, app, ui.available_width() - room - asked, drawn);
            approvals(ui, app, ui.available_width() - room, drawn);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                send(ui, app, asks, enter, drawn);
                if let Some(full) = full {
                    let text = RichText::new(format!("{:.0} %", full * 100.0)).size(carbon::LABEL);
                    let text = text.color(carbon::of(ui).text_helper);
                    let hint = "So much of what the model can take is used by this chat. Near the \
                                end the chat is summed up, and goes on with that";
                    ui.add(egui::Label::new(text).selectable(false)).hint(hint);
                }
            });
        });
    });
    let rect = shown.response.rect;
    let (wide, ink) = if focus { (2.0, t.focus) } else { (1.0, t.border_strong_01) };
    let line = Stroke::new(wide, ink);
    ui.painter().rect_stroke(rect, carbon::AI_ROUND, line, egui::StrokeKind::Inside);
    ui.data_mut(|d| d.insert_temp(id, rect));
    drawn.prompt = Some(rect);
}

/// What the user points at with what they write, in tags as Carbon has them: each can be taken away.
fn pointed_at(ui: &mut Ui, app: &mut App, drawn: &mut Drawn) {
    let all = app.pointed_at();
    if all.is_empty() {
        app.ai.about.clear();
        return;
    }
    let t = carbon::of(ui);
    let mut gone = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
        for (of, name, _) in all {
            const TALL: f32 = 24.0;
            let most = ui.max_rect().width() - 8.0 - TALL;
            let font = carbon::sans(carbon::LABEL);
            let mut job =
                egui::text::LayoutJob::simple_singleline(name.clone(), font, t.text_primary);
            job.wrap = egui::text::TextWrapping::truncate_at_width(most);
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let size = Vec2::new(galley.size().x + 8.0 + TALL, TALL);
            let (rect, tag) = ui.allocate_exact_size(size, Sense::hover());
            ui.painter().rect_filled(rect, TALL / 2.0, t.tag_gray.background);
            let at = egui::pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(at, galley, t.text_primary);
            tag.hint(format!("You point at {name}"));
            let close = Rect::from_min_max(egui::pos2(rect.right() - TALL, rect.top()), rect.max);
            let id = ui.scope_id().with(("pointed at", of));
            if carbon::icon_button_at(ui, close, id, Icon::Close).hint("Not about this").clicked() {
                gone = Some(of);
            }
            drawn.about.push(close);
        }
    });
    if let Some(gone) = gone {
        app.ai.about.retain(|of| *of != gone);
    }
}

/// The field for what is said. Whether Enter was pressed in it.
fn write(ui: &mut Ui, app: &mut App, asks: Option<bool>, drawn: &mut Drawn) -> bool {
    let t = carbon::of(ui);
    let id = input_id();
    if std::mem::take(&mut app.ai.focus) {
        ui.memory_mut(|m| m.request_focus(id));
    }
    // Enter sends, and Shift+Enter is another line.
    let enter = ui.memory(|m| m.has_focus(id)) && ui.input_mut(entered);
    let hint = match asks {
        Some(true) => "Write an answer",
        Some(false) => "Say what it should do instead",
        None => "Ask about your data",
    };
    let frame = egui::Frame::new().inner_margin(Margin { left: 8, right: 8, top: 8, bottom: 4 });
    let shown = frame.show(ui, |ui| {
        ui.visuals_mut().text_edit_bg_color = Some(Color32::TRANSPARENT);
        ui.visuals_mut().extreme_bg_color = t.chat_prompt_background;
        let row = ui.text_style_height(&egui::TextStyle::Body);
        let area = egui::ScrollArea::vertical().id_salt("written").max_height(LINES * row);
        area.auto_shrink([false, true]).show(ui, |ui| {
            egui::TextEdit::multiline(&mut app.ai.input)
                .id(id)
                .frame(egui::Frame::NONE)
                .hint_text(RichText::new(hint).color(t.text_placeholder))
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .show(ui)
                .response
        })
    });
    drawn.input = Some(shown.response.rect);
    enter
}

/// The button that sends what is written, or stops what goes on.
fn send(ui: &mut Ui, app: &mut App, asks: Option<bool>, enter: bool, drawn: &mut Drawn) {
    let works = app.ai.chat.as_ref().is_some_and(Chat::at_work);
    let written = !app.ai.input.trim().is_empty();
    let can = written && (asks.is_some() || (app.ai.link == Link::Ready && !works));
    // While something goes on it can be stopped, unless there is something to say to it.
    let t = carbon::of(ui);
    let button = if works && !can {
        let stop = sends(ui, Icon::Stop, "Stop", t.icon_primary, true);
        if stop.clone().hint("Stop what the AI does").clicked() {
            app.ai.act(Act::Stop);
        }
        stop
    } else {
        let send = sends(ui, Icon::Send, "Send", t.interactive, can);
        let send = send.hint("Send: Enter. Shift+Enter begins a new line");
        if (can && send.clicked()) || (enter && can) {
            app.ai.act(Act::Say);
        }
        send
    };
    drawn.send = Some(button.rect);
}

/// Carbon's button at the end of a prompt line: an icon in the colour of what can be done.
fn sends(ui: &mut Ui, icon: Icon, name: &str, ink: Color32, can: bool) -> egui::Response {
    let t = carbon::of(ui);
    let sense = if can { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(SEND), sense);
    let fill = match (can, response.is_pointer_button_down_on(), response.hovered()) {
        (true, true, _) => t.background_active,
        (true, _, true) => t.background_hover,
        _ => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, 4.0, fill);
    if response.has_focus() {
        let ring = Stroke::new(2.0, t.focus);
        ui.painter().rect_stroke(rect, 4.0, ring, egui::StrokeKind::Inside);
    }
    let at = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    let ink = if can { ink } else { t.icon_disabled };
    carbon::paint_icon(ui.painter(), at, icon, ink);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can, name));
    response
}

/// Whether Enter was pressed, which the text does not get then. egui would take Shift+Enter for it.
fn entered(input: &mut egui::InputState) -> bool {
    let before = input.events.len();
    input.events.retain(|event| {
        let egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } = event else {
            return true;
        };
        modifiers.shift || modifiers.alt
    });
    input.events.len() < before
}

fn models(ui: &mut Ui, app: &mut App, width: f32, drawn: &mut Drawn) {
    let now = app.ai.model(&app.settings.ai);
    let name = now.as_ref().map_or("Choose a model", |m| m.label()).to_owned();
    let mut id = now.map(|m| m.id).unwrap_or_default();
    let was = id.clone();
    let can = app.ai.link == Link::Ready && !app.ai.models.is_empty();
    let field = ui.add_enabled_ui(can, |ui| {
        let wide = Dropdown::inline_width(ui, &name, 8.0, carbon::BODY).min(width).max(80.0);
        let list = Dropdown::new("model", name).width(wide).height(SEND).inline();
        list.show(ui, |ui| {
            if let Some(server) = &app.settings.ai.server {
                carbon::menu_heading(ui, &server.called());
            }
            for model in &app.ai.models {
                carbon::option(ui, &mut id, model.id.clone(), model.label());
            }
        })
    });
    let hint = "The model that answers, of those the server has";
    drawn.model = Some(field.inner.hint(hint).rect);
    if id != was {
        app.ai.act(Act::Pick(id));
    }
}
