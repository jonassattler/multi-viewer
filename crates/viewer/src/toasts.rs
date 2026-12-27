//! What the viewer says by itself, in cards over the panels at the bottom left: Carbon's toast
//! notifications. Each goes by itself after a while, or by its ×. The lowest says what is being
//! done, once that takes a while, and stays until it is done.

use egui::text::LayoutJob;
use egui::{vec2, Align2, Id, Order, Rect, RichText, Ui};

use crate::app::{Action, App, Notice, SeriesData};
use crate::carbon::{self, Hint, Icon, Severity};
use crate::files::Status;
use crate::tr;

/// How wide a card is.
const WIDTH: f32 = 320.0;
/// How far they are from the window's edges, and from one another.
const AROUND: f32 = 16.0;
const BETWEEN: f32 = 8.0;
/// How many are there at once at most, and how many lines of what they say.
const MOST: usize = 4;
const LINES: usize = 8;
/// How long something is done, in seconds, before a card says so, and how long that one stays after:
/// what follows on it is in the same card.
const PATIENCE: f64 = 0.5;
const LINGERS: f64 = 0.3;

/// How long a card is there, in seconds: an error is longer to read, and matters more.
fn life(error: bool) -> f64 {
    if error {
        12.0
    } else {
        5.0
    }
}

/// The cards, from one frame to the next.
#[derive(Default)]
pub struct Toasts {
    /// When the last frame was, and whether the pointer was on them in it.
    at: f64,
    held: bool,
    /// How high they were together.
    high: f32,
    working: Option<Working>,
    /// Where they were in the last frame, for the tests.
    pub last: Drawn,
}

/// What is being done.
struct Working {
    since: f64,
    /// When it still was.
    seen: f64,
    text: String,
    /// Whether it is scripts, which can be stopped.
    scripts: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub cards: Vec<Card>,
    /// That of what is being done.
    pub working: Option<Rect>,
    /// How many more there are than have room.
    pub more: usize,
}

#[derive(Clone, Debug)]
pub struct Card {
    pub text: String,
    pub error: bool,
    /// How often it was said.
    pub times: usize,
    pub rect: Rect,
    pub close: Rect,
}

/// What the cards say, the oldest first: what is said again is in the card that is there.
fn said(notices: &mut [Notice], now: f64) -> Vec<(Notice, usize)> {
    let mut all: Vec<(Notice, usize)> = Vec::new();
    for n in notices.iter().filter(|n| n.until.is_none_or(|until| until > now)) {
        let same = all.iter().position(|(o, _)| (&o.text, o.error) == (&n.text, n.error));
        let times = same.map_or(0, |i| all.remove(i).1);
        all.push((n.clone(), times + 1));
    }
    // From when they are seen first, and once more from when they are said again.
    for (n, _) in all.iter_mut().filter(|(n, _)| n.until.is_none()) {
        n.until = Some(now + life(n.error));
        let same = |o: &&mut Notice| (&o.text, o.error) == (&n.text, n.error);
        let there = |o: &&mut Notice| o.until.is_none_or(|until| until > now);
        notices.iter_mut().filter(same).filter(there).for_each(|o| o.until = n.until);
    }
    all
}

/// What is being done, in words, and whether it is scripts. None if there is nothing to say of it.
fn doing(app: &App) -> Option<(String, bool)> {
    if app.jobs.loud() == 0 {
        return None;
    }
    let opens = |s: &Status| matches!(s, Status::Opening | Status::Loading);
    let opening = app.files.iter().filter(|f| opens(&f.status) || f.dbc_busy);
    let opening: Vec<String> = opening.map(|f| f.name()).collect();
    if !opening.is_empty() {
        let new = app.files.iter().filter(|f| f.status == Status::Opening);
        let found = match new.map(|f| f.progress.found()).sum::<usize>() {
            0 => String::new(),
            n => tr!("toast-found", n = n),
        };
        return Some((tr!("toast-reading", files = opening.join(", "), found = found), false));
    }
    if let Some(text) = app.python_does() {
        return Some((text, true));
    }
    let reading = app.data.values().filter(|d| matches!(d, SeriesData::Loading)).count();
    let text = match app.maps.says() {
        Some(maps) => maps,
        None if reading == 1 => tr!("toast-reading-one").to_owned(),
        None if reading > 1 => tr!("toast-reading-many", reading = reading),
        None => {
            let export = app.export.doing.clone();
            export.unwrap_or_else(|| tr!("toast-reading-any").to_owned())
        }
    };
    Some((text, false))
}

impl Toasts {
    /// Follow what is being done. Whether there is to be a card of it.
    fn follow(&mut self, doing: Option<(String, bool)>, now: f64) -> bool {
        match (doing, &mut self.working) {
            (Some((text, scripts)), Some(w)) => {
                (w.seen, w.text, w.scripts) = (now, text, scripts);
            }
            (Some((text, scripts)), none) => {
                *none = Some(Working { since: now, seen: now, text, scripts });
            }
            (None, Some(w)) if now - w.seen < LINGERS && w.seen - w.since >= PATIENCE => {}
            (None, _) => self.working = None,
        }
        self.working.as_ref().is_some_and(|w| w.seen - w.since >= PATIENCE)
    }
}

/// The cards there are, over everything that was there before them.
pub fn show(ui: &Ui, app: &mut App) {
    let ctx = ui.ctx();
    let now = ctx.input(|i| i.time);
    let mut toasts = std::mem::take(&mut app.toasts);
    toasts.last = Drawn::default();
    if toasts.held {
        // Nothing goes while it is being read.
        let since = now - toasts.at;
        let there = app.notices.iter_mut().filter_map(|n| n.until.as_mut());
        there.filter(|until| **until > toasts.at).for_each(|until| *until += since);
    }
    toasts.at = now;
    let new = app.notices.iter().any(|n| n.until.is_none());
    let cards = said(&mut app.notices, now);
    let works = toasts.follow(doing(app), now);
    if let Some(next) = cards.iter().filter_map(|(n, _)| n.until).reduce(f64::min) {
        ctx.request_repaint_after_secs((next - now) as f32);
    }
    if toasts.working.is_some() {
        ctx.request_repaint_after_secs(0.1);
    }
    toasts.held = false;
    if !cards.is_empty() || works {
        let id = Id::unique("toasts");
        let area = egui::Area::new(id)
            .order(Order::Foreground)
            .anchor(Align2::LEFT_BOTTOM, vec2(AROUND, -AROUND))
            .default_width(WIDTH);
        let shown = area.show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.spacing_mut().item_spacing.y = BETWEEN;
            stack(ui, app, &mut toasts, &cards, works);
        });
        let shown = shown.response;
        if new {
            // Over a dialog too: it may be of that.
            ctx.move_to_top(shown.layer_id);
        }
        if shown.rect.height() != toasts.high {
            // They stand on what they were as high as: only the next frame has them at the bottom.
            toasts.high = shown.rect.height();
            ctx.request_repaint();
        }
        let over = |p| shown.rect.contains(p) && ctx.layer_id_at(p) == Some(shown.layer_id);
        toasts.held = ctx.pointer_latest_pos().is_some_and(over);
    }
    app.toasts = toasts;
}

fn stack(ui: &mut Ui, app: &mut App, toasts: &mut Toasts, cards: &[(Notice, usize)], works: bool) {
    let t = carbon::of(ui);
    let (older, shown) = cards.split_at(cards.len().saturating_sub(MOST));
    toasts.last.more = older.len();
    if !older.is_empty() {
        let more = carbon::toast(ui, Some(Severity::Info), |ui| {
            ui.label(tr!("toast-more", n = older.len()));
        });
        more.response.hint_ui(|ui| {
            for (n, _) in older.iter().rev().take(20) {
                ui.label(&n.text);
            }
        });
    }
    for (n, times) in shown {
        let severity = if n.error { Severity::Error } else { Severity::Info };
        let card = carbon::toast(ui, Some(severity), |ui| {
            let close = ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                let close = carbon::icon_button(ui, Icon::Close, 20.0).hint(tr!("toast-dismiss"));
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    says(ui, &n.text);
                    if *times > 1 {
                        let times = tr!("toast-times", n = *times);
                        ui.label(RichText::new(times).size(carbon::LABEL).color(t.text_secondary));
                    }
                });
                close
            });
            close.inner
        });
        let close = card.inner;
        if close.clicked() {
            let same = |o: &&mut Notice| (&o.text, o.error) == (&n.text, n.error);
            app.notices.iter_mut().filter(same).for_each(|o| o.until = Some(f64::NEG_INFINITY));
        }
        toasts.last.cards.push(Card {
            text: n.text.clone(),
            error: n.error,
            times: *times,
            rect: card.response.rect,
            close: close.rect,
        });
    }
    let Some(work) = toasts.working.as_ref().filter(|_| works) else { return };
    let card = carbon::toast(ui, None, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let text = says(ui, &work.text);
        if work.scripts {
            crate::post::ui::queue_popover(text, app);
            let stop = ui.link(tr!("toast-stop"));
            app.post.last.stop = Some(stop.rect);
            if stop.hint(tr!("toast-stop.hint")).clicked() {
                app.act(Action::StopScripts);
            }
        }
    });
    toasts.last.working = Some(card.response.rect);
}

/// What a card says, in as many lines as it takes, but for what is very long: the hint has all of it.
fn says(ui: &mut Ui, text: &str) -> egui::Response {
    let ink = carbon::of(ui).text_primary;
    let room = ui.available_width();
    let mut job = LayoutJob::simple(text.to_owned(), carbon::sans(carbon::BODY), ink, room);
    job.wrap.max_rows = LINES;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let cut = galley.elided;
    // As high as the ×, so that one line is in the middle of the card.
    ui.set_min_height(20.0);
    let label = ui.add(egui::Label::new(galley).show_tooltip_when_elided(false));
    match cut {
        true => label.hint(text),
        false => label,
    }
}
