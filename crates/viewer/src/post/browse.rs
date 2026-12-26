//! The list of scripts in both dialogs: a search over all that a script says of itself, the kinds to
//! show under it, and the scripts, by their kinds and folders or, while something is searched for,
//! the best first. These are Carbon's tree view: a folder is closed and opened by a click or with the
//! arrow keys, and stays so for the next dialog.

use std::collections::HashSet;
use std::f32::consts::FRAC_PI_2;
use std::ops::Range;

use egui::{vec2, Color32, CornerRadius, EventFilter, Id, Key, Modifiers, Rect, Sense, Ui, Vec2};

use super::{Kind, Script, ScriptKind};
use crate::carbon::{self, Hint};
use crate::i18n::Spoken;
use crate::search::Pattern;
use crate::tr;

/// The search, the kinds, and the script that is picked.
#[derive(Clone, Debug)]
pub struct Browse {
    pub search: String,
    /// The kinds that are shown; all of them where none is picked.
    pub kinds: Vec<ScriptKind>,
    /// The script that is picked, by its key.
    pub picked: Option<String>,
    /// Not shown yet: the search takes the keys once it is.
    fresh: bool,
    /// Whether what is picked is to be scrolled into sight.
    reveal: bool,
    /// The folders whose scripts are not listed.
    closed: HashSet<Folder>,
}

/// A folder, by the kind of the scripts in it and the folders that lead to it, itself the last.
pub type Folder = (ScriptKind, Vec<String>);

/// Where it drew its widgets.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub search: Rect,
    /// What takes the kinds away again, and the kinds, each with whether it can be picked.
    pub all: Rect,
    pub kinds: Vec<(ScriptKind, Rect, bool)>,
    /// The folders, and the scripts in those that are open, by their keys.
    pub folders: Vec<(Folder, Rect)>,
    pub scripts: Vec<(String, Rect)>,
    /// Whether what was searched for is nowhere, and what is like it is listed.
    pub near: bool,
}

impl Default for Drawn {
    fn default() -> Drawn {
        Drawn {
            search: Rect::NOTHING,
            all: Rect::NOTHING,
            kinds: Vec::new(),
            folders: Vec::new(),
            scripts: Vec::new(),
            near: false,
        }
    }
}

/// What was done with the list in a frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Did {
    /// Another script was picked.
    pub picked: bool,
    /// Enter was pressed in the search, or a script was clicked twice: that one it is.
    pub entered: bool,
}

/// How wide the list is beside what is said of the script that is picked.
pub const LIST_W: f32 = 256.0;
const SEARCH_H: f32 = 32.0;
/// Carbon's tree view: how high a line is, what is left and right of what is in it, how much further
/// in what is in a folder is than the folder, how far from the caret of that its name begins, which is
/// where the names of the scripts beside it do, and how wide the mark of what is picked is.
const ROW_H: f32 = 32.0;
const PAD: f32 = 16.0;
const DEEPER: f32 = 16.0;
const CARET: f32 = 24.0;
const MARK: f32 = 4.0;
/// How long a caret takes to turn, in seconds.
const TURN: f32 = 0.11;
/// With what was found under the name.
const FOUND_H: f32 = 44.0;
/// What is above a category but for the first, and how much of its colour is in its ground.
const ABOVE: f32 = 8.0;
const TINT: f32 = 0.16;

/// A script that is listed, and where in it was found what is searched for.
struct Found<'a> {
    script: &'a Script,
    hit: Option<Hit>,
}

/// A line of the list: a category, or a folder or a script under it.
enum Line<'a> {
    Kind(ScriptKind),
    /// `holds`, whether what is picked is in it and not seen, as it is closed.
    Folder {
        is: Folder,
        open: bool,
        holds: bool,
    },
    Script {
        script: &'a Script,
        hit: Option<&'a Hit>,
        /// In how many folders it is.
        deep: usize,
    },
}

impl Line<'_> {
    /// Of what can have the keys.
    fn id(&self) -> Option<Id> {
        match self {
            Line::Kind(_) => None,
            Line::Folder { is, .. } => Some(Id::unique(("listed folder", is))),
            Line::Script { script, .. } => Some(Id::unique(("listed script", &script.key))),
        }
    }

    fn deep(&self) -> usize {
        match self {
            Line::Kind(_) => 0,
            Line::Folder { is: (_, to), .. } => to.len() - 1,
            Line::Script { deep, .. } => *deep,
        }
    }
}

impl Browse {
    pub fn new(kinds: &[ScriptKind]) -> Browse {
        Browse {
            search: String::new(),
            kinds: kinds.to_vec(),
            picked: None,
            fresh: true,
            reveal: false,
            closed: HashSet::new(),
        }
    }

    /// Whether one of the folders a script is in is closed.
    fn hides(&self, script: &Script) -> bool {
        let folders = script.folders();
        (1..=folders.len()).any(|n| self.closed.contains(&folder_of(script.kind, &folders[..n])))
    }

    /// Open or close a folder.
    fn toggle(&mut self, folder: Folder) {
        if !self.closed.remove(&folder) {
            self.closed.insert(folder);
        }
    }

    /// Pick a script, and have it in sight.
    pub fn pick(&mut self, key: impl Into<String>) {
        self.picked = Some(key.into());
        self.reveal = true;
    }

    fn shows(&self, kind: ScriptKind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }

    /// The search and the kinds, over the list and what is beside it.
    pub fn head(&mut self, ui: &mut Ui, scripts: &[&Script], drawn: &mut Drawn) -> Did {
        let mut did = Did::default();
        let before = self.search.clone();
        let id = Id::unique("script search has the keys");
        // Up and down go through the list from here: in one line of text they are of no use.
        if ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_default() {
            let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
            let by = i32::from(pressed(Key::ArrowDown)) - i32::from(pressed(Key::ArrowUp));
            if by != 0 {
                did.picked = self.step(scripts, by);
            }
        }
        let hint = tr!("post-search");
        let field = carbon::search(ui, &mut self.search, "script search", hint, SEARCH_H);
        let has_keys = field.has_focus();
        ui.data_mut(|d| d.insert_temp(id, has_keys));
        drawn.search = field.rect;
        if std::mem::take(&mut self.fresh) {
            field.request_focus();
            self.closed = ui.data(|d| d.get_temp(closed_id())).unwrap_or_default();
        }
        did.entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let (found, _) = found(scripts, &self.search);
        self.filter(ui, scripts, &found, drawn);
        if self.search != before && !self.search.trim().is_empty() {
            // The best of what is found is what is meant, until another one is picked.
            let best = found.iter().find(|f| f.script.error.is_none() && self.shows(f.script.kind));
            if let Some(best) = best.filter(|f| self.picked.as_ref() != Some(&f.script.key)) {
                self.pick(&best.script.key);
                did.picked = true;
            }
        }
        did
    }

    /// Go to the next script of the list, or the one before, past those in closed folders.
    fn step(&mut self, scripts: &[&Script], by: i32) -> bool {
        let (mut listed, _) = found(scripts, &self.search);
        listed.retain(|f| self.shows(f.script.kind));
        let at = listed.iter().position(|f| self.picked.as_ref() == Some(&f.script.key));
        let seen = |f: &&Found| f.hit.is_some() || !self.hides(f.script);
        let to = match at {
            Some(at) if by < 0 => listed[..at].iter().rev().find(seen),
            Some(at) => listed[at + 1..].iter().find(seen),
            None => listed.iter().find(seen),
        };
        let Some(to) = to.map(|f| f.script.key.clone()) else { return false };
        self.pick(to);
        true
    }

    /// The kinds of scripts, of which any number can be picked: Carbon's selectable tags.
    fn filter(&mut self, ui: &mut Ui, scripts: &[&Script], found: &[Found], drawn: &mut Drawn) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(8.0);
            let of = |kind: ScriptKind| found.iter().filter(|f| f.script.kind == kind).count();
            let all = carbon::selectable_tag(
                ui,
                None,
                tr!("post-all"),
                found.len(),
                self.kinds.is_empty(),
            );
            drawn.all = all.rect;
            if all.hint(tr!("post-all.hint")).clicked() {
                self.kinds.clear();
            }
            for kind in ScriptKind::ALL {
                let any = scripts.iter().any(|s| s.kind == kind);
                let mut on = self.kinds.contains(&kind);
                let icon = |ground: Color32| (kind.icon(), kind.ink_on(ground));
                let tag = ui.add_enabled_ui(any || on, |ui| {
                    carbon::selectable_tag(ui, Some(&icon), kind.title(), of(kind), on)
                });
                drawn.kinds.push((kind, tag.inner.rect, any || on));
                let hint = tr!("post-kind.hint");
                let tag = tag.inner.hint(hint);
                if tag.hint_disabled(tr!("post-kind.disabled")).clicked() {
                    on = !on;
                    self.kinds.retain(|k| *k != kind);
                    if on {
                        self.kinds.push(kind);
                    }
                }
            }
        });
    }

    /// The scripts that were found, of the kinds that are shown.
    pub fn list(&mut self, ui: &mut Ui, scripts: &[&Script], drawn: &mut Drawn) -> Did {
        let mut did = Did::default();
        ui.spacing_mut().item_spacing.y = 0.0;
        let (mut found, near) = found(scripts, &self.search);
        let everywhere = found.len();
        found.retain(|f| self.shows(f.script.kind));
        drawn.near = near && !found.is_empty();
        if found.is_empty() {
            self.nothing(ui, everywhere);
            return did;
        }
        // What is picked is one of those that are seen.
        if !found.iter().any(|f| self.picked.as_ref() == Some(&f.script.key)) {
            let first = found.iter().find(|f| f.script.error.is_none()).unwrap_or(&found[0]);
            self.picked = Some(first.script.key.clone());
            did.picked = true;
        }
        // What is to be in sight is not in a closed folder.
        let picked = found.iter().find(|f| self.picked.as_ref() == Some(&f.script.key));
        if let Some(f) = picked.filter(|f| self.reveal && f.hit.is_none()) {
            let folders = f.script.folders();
            let leads = |(kind, to): &Folder| {
                *kind == f.script.kind && to.iter().zip(&folders).all(|(a, b)| a == b)
            };
            self.closed.retain(|closed| !(closed.1.len() <= folders.len() && leads(closed)));
        }
        let lines = self.lines(&found);
        let mut toggled = keys(ui, &lines);
        let stop = self.stop(ui, &lines);
        let area = egui::ScrollArea::vertical().auto_shrink(false).id_salt("scripts");
        area.show(ui, |ui| {
            if near {
                let text = tr!("post-similar");
                ui.add_space(4.0);
                carbon::helper(ui, text);
                ui.add_space(4.0);
            }
            for (i, line) in lines.iter().enumerate() {
                let stop = stop == Some(i);
                match line {
                    Line::Kind(kind) => {
                        // Not over the first one: it is under the kinds already.
                        ui.add_space(if i == 0 { 0.0 } else { ABOVE });
                        heading(ui, *kind);
                    }
                    Line::Folder { is, open, holds } => {
                        let row = folder(ui, is, *open, *holds, stop);
                        drawn.folders.push((is.clone(), row.rect));
                        if row.clicked() {
                            toggled = Some(is.clone());
                        }
                    }
                    Line::Script { script, hit, deep } => {
                        let picked = self.picked.as_ref() == Some(&script.key);
                        let row = row(ui, script, *hit, *deep, picked, stop);
                        drawn.scripts.push((script.key.clone(), row.rect));
                        if picked && std::mem::take(&mut self.reveal) {
                            row.scroll_to_me(None);
                        }
                        if row.clicked() && !picked {
                            self.picked = Some(script.key.clone());
                            did.picked = true;
                        }
                        did.entered |= row.double_clicked();
                    }
                }
            }
        });
        if let Some(folder) = toggled {
            self.toggle(folder);
            ui.data_mut(|d| d.insert_temp(closed_id(), self.closed.clone()));
            ui.ctx().request_repaint();
        }
        did
    }

    /// What was found as it is listed: under its kinds and folders, but for what is in closed ones,
    /// or just so while something is searched for.
    fn lines<'a>(&self, found: &'a [Found<'a>]) -> Vec<Line<'a>> {
        let picked = found.iter().find(|f| self.picked.as_ref() == Some(&f.script.key));
        let picked = picked.map(|f| (f.script.kind, f.script.folders()));
        let mut lines = Vec::new();
        let mut above = None;
        let mut within: Vec<&str> = Vec::new();
        for Found { script, hit } in found {
            let hit = hit.as_ref();
            if hit.is_some() {
                lines.push(Line::Script { script, hit, deep: 0 });
                continue;
            }
            if above.replace(script.kind) != Some(script.kind) {
                lines.push(Line::Kind(script.kind));
                within.clear();
            }
            let folders = script.folders();
            let same = within.iter().zip(&folders).take_while(|(a, b)| a == b).count();
            for deep in same..folders.len() {
                // Nothing of one that is in a closed one.
                let mut around = (1..=deep).map(|n| folder_of(script.kind, &folders[..n]));
                if around.any(|of| self.closed.contains(&of)) {
                    break;
                }
                let to = &folders[..=deep];
                let is = folder_of(script.kind, to);
                let open = !self.closed.contains(&is);
                let within = |(kind, folders): &(ScriptKind, Vec<&str>)| {
                    *kind == script.kind && folders.starts_with(to)
                };
                let holds = !open && picked.as_ref().is_some_and(within);
                lines.push(Line::Folder { is, open, holds });
            }
            if !self.hides(script) {
                lines.push(Line::Script { script, hit, deep: folders.len() });
            }
            within = folders;
        }
        lines
    }

    /// Which line the tab key comes to: the one that has the keys, else what is picked, or the folder
    /// that is in, else the first.
    fn stop(&self, ui: &Ui, lines: &[Line]) -> Option<usize> {
        let has = ui.memory(|m| m.focused());
        let of = |is: &dyn Fn(&Line) -> bool| lines.iter().position(is);
        of(&|line| has.is_some() && line.id() == has)
            .or_else(|| {
                of(&|line| match line {
                    Line::Kind(_) => false,
                    Line::Folder { holds, .. } => *holds,
                    Line::Script { script, .. } => self.picked.as_ref() == Some(&script.key),
                })
            })
            .or_else(|| of(&|line| line.id().is_some()))
    }

    /// That there is nothing to list, and what there would be otherwise.
    fn nothing(&mut self, ui: &mut Ui, everywhere: usize) {
        ui.spacing_mut().item_spacing.y = 8.0;
        let searched = !self.search.trim().is_empty();
        let kinds: Vec<&str> = self.kinds.iter().map(|kind| kind.title()).collect();
        let text = match (searched, everywhere) {
            (true, 0) => tr!("post-found-none").to_owned(),
            (true, 1) => tr!("post-found-other", kinds = listed(&kinds)),
            (true, n) => tr!("post-found-others", kinds = listed(&kinds), n = n),
            (false, _) => tr!("post-none-of-kind").to_owned(),
        };
        carbon::helper(ui, text);
        let (says, clear) = match everywhere {
            0 => (tr!("post-search-clear"), true),
            _ => (tr!("post-kinds-all"), false),
        };
        if ui.add(carbon::Button::ghost(says).size(carbon::Size::Sm)).clicked() {
            match clear {
                true => self.search.clear(),
                false => self.kinds.clear(),
            }
        }
    }
}

fn folder_of(kind: ScriptKind, folders: &[&str]) -> Folder {
    (kind, folders.iter().map(|name| (*name).to_owned()).collect())
}

/// Where the folders that are closed are kept for the next dialog.
fn closed_id() -> Id {
    Id::unique("closed folders of scripts")
}

fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [some @ .., last] => tr!("post-list-or", most = some.join(", "), last = last),
    }
}

/// What the arrow keys do where a line of the list has them, which is what they do in Carbon's: up and
/// down go to the line before and after it. Right opens a folder, and goes into one that is open. Left
/// closes that, and goes to the folder that anything else is in. The folder that is to be opened or
/// closed.
fn keys(ui: &Ui, lines: &[Line]) -> Option<Folder> {
    let has = ui.memory(|m| m.focused())?;
    let at = lines.iter().position(|line| line.id() == Some(has))?;
    let filter = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..<_>::default() };
    ui.memory_mut(|m| m.set_focus_lock_filter(has, filter));
    let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    let after = || lines[at + 1..].iter().find_map(Line::id);
    let to = if pressed(Key::ArrowDown) {
        after()
    } else if pressed(Key::ArrowUp) {
        lines[..at].iter().rev().find_map(Line::id)
    } else if pressed(Key::ArrowRight) {
        match &lines[at] {
            Line::Folder { is, open: false, .. } => return Some(is.clone()),
            Line::Folder { .. } => after(),
            _ => None,
        }
    } else if pressed(Key::ArrowLeft) {
        match &lines[at] {
            Line::Folder { is, open: true, .. } => return Some(is.clone()),
            line => {
                let around = |above: &&Line| above.deep() < line.deep();
                lines[..at].iter().rev().find(around).and_then(Line::id)
            }
        }
    } else {
        None
    };
    if let Some(to) = to {
        ui.memory_mut(|m| m.request_focus(to));
    }
    None
}

/// What is above the scripts of a category: its name on a ground of its colour, which no line of the
/// tree has, and its icon.
fn heading(ui: &mut Ui, kind: ScriptKind) {
    let t = carbon::of(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, kind.title()));
    if !ui.is_rect_visible(rect) {
        return;
    }
    let ground = t.layer_01.lerp_to_gamma(kind.colour(t), TINT);
    ui.painter().rect_filled(rect, CornerRadius::ZERO, ground);
    let icon = egui::pos2(rect.left() + PAD + 8.0, rect.center().y);
    let icon = Rect::from_center_size(icon, Vec2::splat(16.0));
    carbon::paint_icon(ui.painter(), icon, kind.icon(), kind.ink_on(ground));
    let whole = 0..kind.title().len();
    let at = egui::pos2(rect.left() + PAD + CARET, rect.center().y);
    marked(ui, at, rect.right() - PAD, carbon::BODY, kind.title(), &[whole], t.text_primary);
}

/// A line of the tree that something is picked with, and its ground. The tab key only comes to the one
/// it is to `stop` at: from there on it is the arrow keys.
fn line(ui: &mut Ui, id: Id, high: f32, picked: bool, stop: bool) -> egui::Response {
    let t = carbon::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
    let response = ui.interact(rect, id, if stop { Sense::click() } else { Sense::CLICK });
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    if response.clicked() {
        response.request_focus();
    } else if response.clicked_elsewhere() {
        response.surrender_focus();
    }
    let ground = match (picked, response.hovered()) {
        (true, true) => t.layer_selected_hover_01,
        (true, false) => t.layer_selected_01,
        (false, true) => t.layer_hover_01,
        (false, false) => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, ground);
    if picked {
        let mark = rect.with_max_x(rect.left() + MARK);
        ui.painter().rect_filled(mark, CornerRadius::ZERO, t.border_interactive);
    }
    if response.has_focus() {
        carbon::focus_ring(ui.painter(), t, rect, false);
    }
    response
}

/// A script: its name and, while something is searched for, where that is.
fn row(
    ui: &mut Ui,
    s: &Script,
    hit: Option<&Hit>,
    deep: usize,
    picked: bool,
    stop: bool,
) -> egui::Response {
    let t = carbon::of(ui);
    let high = if hit.is_some() { FOUND_H } else { ROW_H };
    let response = line(ui, Id::unique(("listed script", &s.key)), high, picked, stop);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::TreeItem, s.error.is_none(), picked, &*s.title)
    });
    let rect = response.rect;
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let ink = match (s.error.is_some(), picked || response.hovered()) {
        (true, _) => t.text_disabled,
        (false, true) => t.text_primary,
        (false, false) => t.text_secondary,
    };
    // In line with the names of the folders beside it.
    let left = rect.left() + PAD + deep as f32 * DEEPER + CARET;
    let mut right = rect.right() - PAD;
    let line = if hit.is_some() { rect.with_max_y(rect.top() + 26.0) } else { rect };
    if hit.is_some() {
        // They are not under their kinds then.
        let at = egui::pos2(left - CARET + 8.0, line.center().y);
        let at = Rect::from_center_size(at, Vec2::splat(16.0));
        carbon::paint_icon(ui.painter(), at, s.kind.icon(), s.kind.colour(t));
    }
    if s.ai.is_some() {
        // At the end, for all names to begin in line.
        let at = egui::pos2(right - carbon::AI_MINI / 2.0, line.center().y);
        let at = Rect::from_center_size(at, Vec2::splat(carbon::AI_MINI));
        carbon::paint_ai_label(ui.painter(), t, at, false);
        right = at.left() - 8.0;
    }
    let none = Vec::new();
    let ranges = hit.map_or(&none, |hit| &hit.name);
    let at = egui::pos2(left, line.center().y);
    let cut = marked(ui, at, right, carbon::BODY, &s.title, ranges, ink);
    if let Some(hit) = hit {
        let ink = if picked { t.text_secondary } else { t.text_helper };
        let at = egui::pos2(left, rect.bottom() - 14.0);
        marked(ui, at, rect.right() - PAD, carbon::LABEL, &hit.says, &hit.in_that, ink);
    }
    match &s.error {
        Some(error) => {
            let file = super::file_of(&s.key);
            response.hint(tr!("post-unusable", file = file, why = error.text))
        }
        None if cut => response.hint(s.title.to_string()),
        None => response,
    }
}

/// A text in one line whose middle is at a height, up to a right edge, with some of it marked as
/// what was searched for. Whether there was no room for all of it.
fn marked(
    ui: &Ui,
    at: egui::Pos2,
    right: f32,
    size: f32,
    text: &str,
    ranges: &[Range<usize>],
    ink: Color32,
) -> bool {
    let t = carbon::of(ui);
    let mut job = egui::text::LayoutJob::default();
    let plain = egui::TextFormat::simple(carbon::sans(size), ink);
    let hit = egui::TextFormat::simple(carbon::semibold(size), t.text_primary);
    let mut from = 0;
    for range in ranges {
        job.append(&text[from..range.start], 0.0, plain.clone());
        job.append(&text[range.clone()], 0.0, hit.clone());
        from = range.end;
    }
    job.append(&text[from..], 0.0, plain);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - at.x).max(0.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let at = egui::pos2(at.x, at.y - galley.size().y / 2.0);
    let cut = galley.elided;
    ui.painter().galley(at, galley, ink);
    cut
}

/// The line of a folder over what is in it, which opens and closes it: there is nothing else to be done
/// with one. While it is closed over what is picked it is marked as that.
fn folder(ui: &mut Ui, folder: &Folder, open: bool, holds: bool, stop: bool) -> egui::Response {
    let t = carbon::of(ui);
    let (_, to) = folder;
    let id = Id::unique(("listed folder", folder));
    let response = line(ui, id, ROW_H, holds, stop);
    let name = to.last().map_or("", String::as_str);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, true, holds, name));
    ui.ctx().accesskit_node_builder(id, |node| node.set_expanded(open));
    let turn = ui.ctx().animate_bool_with_time(id, open, TURN);
    let rect = response.rect;
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let [ink, caret] = match holds || response.hovered() {
        true => [t.text_primary, t.icon_primary],
        false => [t.text_secondary, t.icon_secondary],
    };
    let left = rect.left() + PAD + (to.len() - 1) as f32 * DEEPER;
    let at = egui::pos2(left + 8.0, rect.center().y);
    carbon::paint_caret(ui.painter(), at, (turn - 1.0) * FRAC_PI_2, caret);
    let at = egui::pos2(left + CARET, rect.center().y);
    match marked(ui, at, rect.right() - PAD, carbon::BODY, name, &[], ink) {
        true => response.hint(name),
        false => response,
    }
}

// --- the search --------------------------------------------------------------------------------

/// Where in a script is what was searched for.
#[derive(Clone, Debug, Default, PartialEq)]
struct Hit {
    /// How well it fits: the more, the better.
    fits: u32,
    /// The parts of its name.
    name: Vec<Range<usize>>,
    /// Where else it is, or else what the script does, and the parts of that.
    says: String,
    in_that: Vec<Range<usize>>,
}

/// The scripts in which every word that is searched for is, each word anywhere: the best first. All
/// of them, in their own order, where nothing is searched for. Where there are none, those that have
/// something like it, and whether it came to that.
fn found<'a>(scripts: &[&'a Script], search: &str) -> (Vec<Found<'a>>, bool) {
    let words: Vec<&str> = search.split_whitespace().collect();
    let patterns: Vec<Pattern> = words
        .iter()
        .map(|word| Pattern::new(word, false))
        .filter(|pattern| !pattern.is_empty())
        .collect();
    if patterns.is_empty() {
        return (scripts.iter().map(|script| Found { script, hit: None }).collect(), false);
    }
    let sorted = |hit: &dyn Fn(&Script) -> Option<Hit>| {
        let hits = scripts.iter().filter_map(|script| {
            let hit = hit(script)?;
            Some(Found { script, hit: Some(hit) })
        });
        let mut found: Vec<Found> = hits.collect();
        let fits = |f: &Found| f.hit.as_ref().map_or(0, |hit| hit.fits);
        // Those that fit as well stay in their order.
        found.sort_by_key(|f| std::cmp::Reverse(fits(f)));
        found
    };
    let there = sorted(&|script| find(script, &patterns));
    if !there.is_empty() {
        return (there, false);
    }
    let near = sorted(&|script| near(script, &words));
    let any = !near.is_empty();
    (near, any)
}

/// What a script says of itself, and how much it says for it that something is in there: what comes
/// before it where it is shown, and whether it is a text to be cut to where that is.
fn says(script: &Script) -> Vec<(u32, String, String)> {
    let mut all = Vec::new();
    let place = super::bare(&script.key);
    let folders = script.folders();
    if !folders.is_empty() {
        all.push((60, String::new(), folders.join(" › ")));
    }
    let file = place.rsplit('/').next().unwrap_or(place);
    all.push((55, format!("{} ", tr!("post-search-in-file")), format!("{file}.py")));
    all.push((50, String::new(), script.kind.title().to_owned()));
    for setting in script.settings.iter() {
        let title = &setting.title;
        for name in each(title) {
            all.push((40, format!("{} ", tr!("post-search-in-setting")), name));
        }
        match &setting.kind {
            Kind::Choice(choices) => {
                for choice in choices.iter().flat_map(each) {
                    all.push((35, format!("{title}: "), choice));
                }
            }
            Kind::Channel(like) => all.push((35, format!("{title}: "), like.clone())),
            _ => {}
        }
    }
    for (much, text) in [(30, &script.description), (20, &script.notes)] {
        all.extend(each(text).map(|text| (much, String::new(), text)));
    }
    // Where it is shown by another name, and what its file may be called after.
    if script.title.translated().is_some() {
        all.push((70, String::new(), script.title.original().to_owned()));
    }
    all
}

/// A text as it is shown, and what the script has for it where that is another one.
fn each(text: &Spoken) -> impl Iterator<Item = String> + '_ {
    let original = text.translated().map(|_| text.original().to_owned());
    std::iter::once(text.to_string()).chain(original)
}

/// Where every one of the words is in a script; None if one is nowhere.
fn find(script: &Script, words: &[Pattern]) -> Option<Hit> {
    let mut hit = Hit::default();
    let says = says(script);
    // The best of where the words are that are not in the name.
    let mut other: Option<(u32, usize)> = None;
    for word in words {
        if let Some(ranges) = word.find(&script.title) {
            hit.fits += match ranges.first() {
                Some(at) if at.start == 0 => 100,
                Some(at) if begins_word(&script.title, at.start) => 90,
                _ => 80,
            };
            hit.name.extend(ranges);
            continue;
        }
        let (n, (much, ..)) = says.iter().enumerate().find(|(_, (.., text))| word.matches(text))?;
        hit.fits += much;
        if other.is_none_or(|(most, _)| *much > most) {
            other = Some((*much, n));
        }
    }
    hit.name = merged(std::mem::take(&mut hit.name));
    match other {
        Some((_, n)) => {
            let (_, before, text) = &says[n];
            let ranges = words.iter().filter_map(|word| word.find(text)).flatten().collect();
            (hit.says, hit.in_that) = excerpt(before, text, merged(ranges));
        }
        None => hit.says = first_line(&script.description),
    }
    Some(hit)
}

/// Whether a word begins there: `average` in `Moving average`, `Speed` in `VehicleSpeed`.
fn begins_word(text: &str, at: usize) -> bool {
    let before = text[..at].chars().next_back();
    let is = text[at..].chars().next();
    match (before, is) {
        (None, _) => true,
        (Some(before), Some(is)) => {
            !before.is_alphanumeric() || (before.is_lowercase() && is.is_uppercase())
        }
        _ => false,
    }
}

fn merged(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        match out.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => out.push(range),
        }
    }
    out
}

fn first_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How much of a text is shown before what was found in it.
const BEFORE: usize = 12;

/// A text from a little before the first of some parts of it on, in one line, after what it is of.
fn excerpt(before: &str, text: &str, parts: Vec<Range<usize>>) -> (String, Vec<Range<usize>>) {
    let first = parts.first().map_or(0, |part| part.start);
    // From the beginning of a word, if not from that of the text.
    let from = match text[..first].char_indices().rev().nth(BEFORE) {
        None => 0,
        Some((far, _)) => match text[far..first].find(char::is_whitespace) {
            Some(gap) => far + gap + text[far + gap..].chars().next().map_or(0, char::len_utf8),
            None => far,
        },
    };
    let mut says = before.to_owned();
    if from > 0 {
        says.push('…');
    }
    let by = says.len();
    // Every line break is one blank, so that all of it stays as long as it was.
    says.extend(
        text[from..].chars().map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c }),
    );
    let parts = parts.into_iter().map(|p| p.start - from + by..p.end - from + by).collect();
    (says, parts)
}

/// Whether every one of the words is like one in the name of a script or in what it says: with a
/// letter wrong, or shortened as `mvavg` is.
fn near(script: &Script, words: &[&str]) -> Option<Hit> {
    let mut fits = 0;
    let says = says(script);
    for word in words {
        let word = word.to_lowercase();
        let like = |text: &str| {
            let text = text.to_lowercase();
            let mut parts = text.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty());
            parts.any(|part| is_like(&word, part))
        };
        fits += if like(&script.title) {
            100
        } else if is_short_for(&word, &script.title.to_lowercase()) {
            80
        } else {
            says.iter().find(|(.., text)| like(text))?.0
        };
    }
    Some(Hit { fits, says: first_line(&script.description), ..Hit::default() })
}

/// Whether a word is written like another one, or like the beginning of that.
fn is_like(word: &str, of: &str) -> bool {
    let word: Vec<char> = word.chars().collect();
    let of: Vec<char> = of.chars().collect();
    let wrong = match word.len() {
        0..=3 => return false,
        4..=7 => 1,
        _ => 2,
    };
    // As long as it is, and a little shorter and longer.
    let long = word.len().saturating_sub(wrong)..=word.len() + wrong;
    long.filter(|n| *n <= of.len()).any(|n| apart(&word, &of[..n]) <= wrong)
}

/// How many letters have to be put in, taken out, changed or swapped to make the one the other.
fn apart(a: &[char], b: &[char]) -> usize {
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    rows[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let other = usize::from(a[i - 1] != b[j - 1]);
            let mut least =
                (rows[i - 1][j] + 1).min(rows[i][j - 1] + 1).min(rows[i - 1][j - 1] + other);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = least;
        }
    }
    rows[a.len()][b.len()]
}

/// Whether a word has the first letter of a name and others of it in their order.
fn is_short_for(word: &str, name: &str) -> bool {
    let mut letters = name.chars().filter(|c| c.is_alphanumeric());
    let first = name.chars().find(|c| c.is_alphanumeric());
    word.chars().count() > 2
        && word.chars().next() == first
        && word.chars().all(|c| letters.any(|l| l == c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn script(key: &str, name: &str, description: &str, settings: serde_json::Value) -> Script {
        let of = json!({"key": key, "name": name, "description": description, "settings": settings,
            "notes": "A segment of 0 is a whole one."});
        Script::from_json(&of).unwrap()
    }

    fn all() -> Vec<Script> {
        let window = json!([{"name": "window", "kind": "int", "default": 5}]);
        let beyond = json!([{"name": "beyond", "kind": "choice", "default": "hold the limit",
            "choices": ["hold the limit", "leave a gap"]}]);
        vec![
            script("timeseries/clip", "Clip", "Values held between two limits.", beyond),
            script(
                "timeseries/moving_average",
                "Moving average",
                "Each value replaced by the mean\nof the window of samples around it.",
                window,
            ),
            script("analysis/engine/orders", "Orders", "The strength of each order.", json!([])),
            script("analysis/spectrum", "Spectrum", "What frequencies there are.", json!([])),
            script("kpi/statistics", "Statistics", "The lowest, highest and mean.", json!([])),
        ]
    }

    fn names(search: &str) -> (Vec<String>, bool) {
        let all = all();
        let (found, near) = found(&all.iter().collect::<Vec<_>>(), search);
        (found.iter().map(|f| f.script.title.to_string()).collect(), near)
    }

    #[test]
    fn words_are_found_wherever_they_are_the_best_first() {
        assert_eq!(names("").0.len(), 5);
        assert_eq!(names(" * ").0.len(), 5);
        // In the name, in any case and any order.
        assert_eq!(names("AVERAGE mov"), (vec!["Moving average".into()], false));
        // One word in the name, the other in what it does.
        assert_eq!(names("average window").0, ["Moving average"]);
        // A setting, what one can be set to, a folder, a kind, the notes, a file.
        assert_eq!(names("gap").0, ["Clip"]);
        assert_eq!(names("engine").0, ["Orders"]);
        assert_eq!(names("kpi").0, ["Statistics"]);
        assert_eq!(names("segment").0.len(), 5);
        assert_eq!(names("moving_av").0, ["Moving average"]);
        // The setting of that name is before what only speaks of one.
        assert_eq!(names("mean").0, ["Moving average", "Statistics"]);
        assert_eq!(names("s*tr*m").0[0], "Spectrum");
        // A name that begins with it comes before one with it in the middle, and these before others.
        assert_eq!(names("or").0[0], "Orders");
    }

    #[test]
    fn what_is_written_wrong_is_found_too_where_nothing_else_is() {
        assert_eq!(names("spectrm"), (vec!["Spectrum".into()], true));
        assert_eq!(names("sepctrum"), (vec!["Spectrum".into()], true));
        assert_eq!(names("statistcis"), (vec!["Statistics".into()], true));
        assert_eq!(names("mvavg"), (vec!["Moving average".into()], true));
        assert_eq!(names("frequncies").0, ["Spectrum"]);
        assert_eq!(names("xyz"), (vec![], false));
        assert_eq!(names("spectrum xyz"), (vec![], false));
    }

    #[test]
    fn it_says_where_it_was_found() {
        let all = all();
        let of = |n: usize, search: &str| {
            let words: Vec<Pattern> =
                search.split(' ').map(|word| Pattern::new(word, false)).collect();
            let hit = find(&all[n], &words).unwrap();
            let name = hit.name.iter().map(|r| all[n].title[r.clone()].to_owned()).collect();
            let there = hit.in_that.iter().map(|r| hit.says[r.clone()].to_owned()).collect();
            (name, hit.says, there)
        };
        let some = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let says = "Values held between two limits.".to_owned();
        assert_eq!(of(0, "cl"), (some(&["Cl"]), says, vec![]));
        assert_eq!(of(0, "gap"), (vec![], "Beyond: leave a gap".into(), some(&["gap"])));
        assert_eq!(of(1, "mov win"), (some(&["Mov"]), "Setting: Window".into(), some(&["Win"])));
        let long = "…by the mean of the window of samples around it.".to_owned();
        assert_eq!(of(1, "mean"), (vec![], long, some(&["mean"])));
        assert_eq!(of(2, "eng"), (vec![], "engine".into(), some(&["eng"])));
    }

    #[test]
    fn a_folder_that_is_closed_over_what_is_picked_says_so() {
        let all = all();
        let (found, _) = found(&all.iter().collect::<Vec<_>>(), "");
        let mut browse = Browse::new(&[]);
        browse.pick("analysis/engine/orders");
        let of = |browse: &Browse| {
            let lines = browse.lines(&found);
            let folder = lines.iter().find_map(|line| match line {
                Line::Folder { is, open, holds } => Some((is.1.clone(), *open, *holds)),
                _ => None,
            });
            let kinds = lines.iter().filter(|line| matches!(line, Line::Kind(_))).count();
            (folder.unwrap(), kinds, lines.len())
        };
        let engine = vec!["engine".to_owned()];
        // Three kinds, one folder and five scripts, and one of these less.
        assert_eq!(of(&browse), ((engine.clone(), true, false), 3, 9));
        browse.toggle((ScriptKind::Analysis, engine.clone()));
        assert_eq!(of(&browse), ((engine.clone(), false, true), 3, 8));
        browse.pick("analysis/spectrum");
        assert_eq!(of(&browse), ((engine, false, false), 3, 8));
    }

    #[test]
    fn arrows_go_through_what_is_listed() {
        let all = all();
        let all: Vec<&Script> = all.iter().collect();
        let mut browse = Browse::new(&[ScriptKind::Analysis]);
        assert!(browse.step(&all, 1));
        assert_eq!(browse.picked.as_deref(), Some("analysis/engine/orders"));
        assert!(browse.step(&all, 1) && !browse.step(&all, 1));
        assert_eq!(browse.picked.as_deref(), Some("analysis/spectrum"));
        assert!(browse.step(&all, -1) && !browse.step(&all, -1));
    }
}
