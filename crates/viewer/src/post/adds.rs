//! What can be added to a series, a group or a file, in lines of their own right under its row in
//! the tree: there once the pointer rests on the row, and what follows is moved down for them.
//!
//! What the pointer is on never moves under it. A row further up keeps its lines for that while the
//! pointer is below them, unless the list can be scrolled by as much; and has them no longer once
//! the pointer has left the list, or went further up.

use std::time::Duration;

use egui::{vec2, CornerRadius, Id, Rect, Sense, Ui, Vec2};

use super::ui::script_menu;
use super::{MadeOf, ScriptKind};
use crate::app::{Action, App};
use crate::carbon::{self, Hint, Icon};
use crate::tree::{Row, ROW_H};

/// How long the pointer rests on a row until what can be added to it is there.
const REST: f64 = 0.3;

/// What is around the icon and the name of what can be added.
const PAD: f32 = 2.0;
const ICON: f32 = 16.0;
const END: f32 = 6.0;

/// A row that has what can be added to it under it, in as many lines as it takes.
#[derive(Clone, Debug, PartialEq)]
struct Open {
    of: MadeOf,
    /// Which of the rows it is.
    row: usize,
    lines: Vec<Vec<ScriptKind>>,
}

impl Open {
    fn tall(&self) -> f32 {
        self.lines.len() as f32 * ROW_H
    }
}

/// The rows of the tree that have such lines.
#[derive(Clone, Debug, Default)]
pub struct Adds {
    /// From the top down.
    open: Vec<Open>,
    /// The row the pointer is on, or whose lines it is on, and since when it rests there.
    rests: Option<(MadeOf, f64)>,
}

/// What is in a line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Row(usize),
    /// A line of what can be added, of one of those that are open.
    Adds(usize, usize),
}

/// How far the list is scrolled, and how much of it is seen.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub offset: f32,
    pub tall: f32,
}

/// What can be added to something, as a script takes it.
fn offered(app: &App, of: MadeOf) -> &'static [ScriptKind] {
    use ScriptKind::{Analysis, Highlight, Kpi, TimeSeries};
    let kpis = app.on_kpis();
    if !(kpis || of.series().is_some()) || !app.can_process(of) {
        return &[];
    }
    match of.series().map_or(TimeSeries, |key| app.kind_of(key)) {
        // In the KPIs tab nothing else can be added.
        TimeSeries if kpis => &[Kpi],
        _ if kpis => &[],
        TimeSeries => &[TimeSeries, Analysis, Highlight],
        // It is not over time, and neither is what is made of it.
        Analysis => &[Analysis, Highlight],
        Highlight | Kpi => &[],
    }
}

fn hint(kind: ScriptKind) -> &'static str {
    match kind {
        ScriptKind::TimeSeries => "Add a time series that a script derives from it",
        ScriptKind::Analysis => "Add an analysis of it, like a spectrum or a histogram",
        ScriptKind::Highlight => "Highlight parts of it that a script finds",
        ScriptKind::Kpi => "Add its KPIs to the tables",
    }
}

fn width(ui: &Ui, kind: ScriptKind) -> f32 {
    let font = carbon::sans(carbon::LABEL);
    let ink = egui::Color32::WHITE;
    let name = ui.painter().layout_no_wrap(kind.title().to_owned(), font, ink);
    PAD + ICON + PAD + name.size().x.ceil() + END
}

/// As many side by side as there is room for.
fn lines(widths: impl Iterator<Item = (ScriptKind, f32)>, room: f32) -> Vec<Vec<ScriptKind>> {
    let mut lines: Vec<Vec<ScriptKind>> = Vec::new();
    let mut left = 0.0;
    for (kind, wide) in widths {
        match lines.last_mut() {
            Some(line) if wide <= left => line.push(kind),
            _ => {
                lines.push(vec![kind]);
                left = room;
            }
        }
        left -= wide;
    }
    lines
}

impl Adds {
    /// Go by the rows as they are now, in a list so wide.
    pub fn refresh(&mut self, ui: &Ui, app: &App, rows: &[Row], wide: f32) {
        if !(app.on_a_page() || app.on_kpis()) {
            *self = Adds::default();
            return;
        }
        let is = |i: usize, of: MadeOf| rows.get(i).and_then(Row::of) == Some(of);
        self.open.retain_mut(|open| {
            if !is(open.row, open.of) {
                let Some(row) = (0..rows.len()).find(|i| is(*i, open.of)) else { return false };
                open.row = row;
            }
            open.lines = lines_of(ui, app, &rows[open.row], wide);
            !open.lines.is_empty()
        });
        self.open.sort_by_key(|open| open.row);
    }

    /// How many lines the list has with so many rows.
    pub fn total(&self, rows: usize) -> usize {
        rows + self.open.iter().map(|open| open.lines.len()).sum::<usize>()
    }

    pub fn at(&self, line: usize) -> At {
        let mut before = 0;
        for (i, open) in self.open.iter().enumerate() {
            let first = open.row + 1 + before;
            if line < first {
                break;
            }
            if line < first + open.lines.len() {
                return At::Adds(i, line - first);
            }
            before += open.lines.len();
        }
        At::Row(line - before)
    }

    /// The row a line is, or belongs to.
    fn row_at(&self, line: usize) -> usize {
        match self.at(line) {
            At::Row(row) => row,
            At::Adds(open, _) => self.open[open].row,
        }
    }

    /// What the pointer is on, if it has such lines: it is one with them.
    pub fn lit(&self) -> Option<MadeOf> {
        let (on, _) = self.rests?;
        self.open.iter().any(|open| open.of == on).then_some(on)
    }

    /// Without any, until the pointer is on another row; how far the list is scrolled then, for what
    /// is seen first in it to stay where it is.
    pub fn close(&mut self, seen: Seen) -> Option<f32> {
        let first = self.row_at((seen.offset / ROW_H) as usize);
        let above: f32 = self.open.iter().filter(|open| open.row < first).map(Open::tall).sum();
        self.rests = self.rests.map(|(of, _)| (of, f64::INFINITY));
        let any = !std::mem::take(&mut self.open).is_empty();
        any.then(|| (seen.offset - above).max(0.0))
    }

    /// Open the lines of the row the pointer rests on, and close those of others. `on` is the line
    /// it is on; how far the list is to be scrolled then, if that is another way than it is.
    pub fn follow(
        &mut self,
        ui: &Ui,
        app: &App,
        rows: &[Row],
        wide: f32,
        on: Option<usize>,
        seen: Seen,
    ) -> Option<f32> {
        // In a menu of one, or while something is dragged, all stays as it is.
        let menu_open = egui::Popup::is_any_open(ui.ctx());
        if menu_open || !ui.is_enabled() || ui.input(|i| i.pointer.any_down()) {
            return None;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) && !self.open.is_empty() {
            return self.close(seen);
        }
        let on = on.map(|line| self.row_at(line));
        let on = on.and_then(|row| Some((row, rows.get(row)?.of()?)));
        let Some((row, of)) = on else {
            let scrolled = self.close(seen);
            self.rests = None;
            return scrolled;
        };
        let (now, still) = ui.input(|i| (i.time, i.pointer.velocity().length() < 40.0));
        let is_open = self.open.iter().any(|open| open.of == of);
        let since = match self.rests {
            Some((was, since)) if was == of && (still || is_open || since > now) => since,
            _ => now,
        };
        self.rests = Some((of, since));
        let left = REST - (now - since);
        if left > 0.0 {
            if left.is_finite() {
                ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
            }
            return None;
        }
        // Those further down are closed: nothing that is pointed at moves by that. Of those further
        // up as many as the list can be scrolled for.
        let mut offset = seen.offset;
        let mut next: Vec<Open> = self.open.iter().filter(|open| open.row < row).cloned().collect();
        next.retain(|open| {
            let goes = open.tall() <= offset;
            if goes {
                offset -= open.tall();
            }
            !goes
        });
        let lines = lines_of(ui, app, &rows[row], wide);
        if !lines.is_empty() {
            next.push(Open { of, row, lines });
        }
        if next == self.open {
            return None;
        }
        self.open = next;
        if !is_open {
            // All of it is to be seen, under the last row in sight as well.
            let above: f32 = self.open.iter().map(Open::tall).sum();
            offset = offset.max((row + 1) as f32 * ROW_H + above - seen.tall);
        }
        ui.ctx().request_repaint();
        Some(offset)
    }

    /// Draw one of the lines, in line with what was made from the same.
    pub fn show(
        &self,
        ui: &Ui,
        app: &App,
        rows: &[Row],
        (open, line): (usize, usize),
        rect: Rect,
        out: &mut Added,
    ) {
        let t = carbon::of(ui);
        let open = &self.open[open];
        let of = open.of;
        let here = self.lit() == Some(of);
        if here {
            // One with its row.
            ui.painter().rect_filled(rect, CornerRadius::ZERO, t.layer_hover_01);
        }
        let mut x = rect.left() + rows[open.row].left_of_results() - PAD;
        for &kind in &open.lines[line] {
            let size = vec2(width(ui, kind), rect.height());
            let button = Rect::from_min_size(egui::pos2(x, rect.top()), size);
            x += size.x;
            let response = ui.interact(button, Id::unique(("add to", of, kind)), Sense::click());
            let opened =
                egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
            // Those of a row further up step back.
            let hot = response.hovered() || opened;
            let ground = if hot { t.layer_selected_hover_01 } else { t.layer_hover_01 };
            let (ink, plus) = match here || hot {
                true => (kind.ink_on(ground), kind.ink_on(ground)),
                false => (t.text_secondary, t.icon_secondary),
            };
            if hot {
                ui.painter().rect_filled(button, CornerRadius::ZERO, ground);
            }
            let icon = Rect::from_center_size(
                egui::pos2(button.left() + PAD + ICON / 2.0, button.center().y),
                Vec2::splat(ICON),
            );
            carbon::paint_icon(ui.painter(), icon, Icon::Add, plus);
            let font = carbon::sans(carbon::LABEL);
            let name = ui.painter().layout_no_wrap(kind.title().to_owned(), font, ink);
            carbon::paint_centred(
                ui.painter(),
                icon.right() + PAD,
                icon.center().y,
                name,
                0.0,
                ink,
            );
            if response.has_focus() {
                let edge = egui::Stroke::new(1.0, t.focus);
                let inside = egui::StrokeKind::Inside;
                ui.painter().rect_stroke(button, CornerRadius::ZERO, edge, inside);
            }
            if here {
                out.adds.push((kind, button));
            }
            out.wants |= response.clicked() && !opened;
            let shown = carbon::menu(&response)
                .show(|ui| script_menu(ui, app, of, Some(kind), &mut out.acts));
            if let Some(menu) = shown {
                out.menu = Some((menu.inner.items, menu.inner.says));
            }
            response.hint(hint(kind));
        }
    }
}

/// What was done with the lines in a frame, and where they were.
#[derive(Default)]
pub struct Added {
    /// Those of the row the pointer is on.
    pub adds: Vec<(ScriptKind, Rect)>,
    pub acts: Vec<Action>,
    /// Whether a menu was opened, which needs the scripts.
    pub wants: bool,
    /// What is in the menu that is open.
    pub menu: Option<Listed>,
}

/// The entries of a menu, and what it says instead of them.
type Listed = (Vec<(String, Rect)>, Option<String>);

fn lines_of(ui: &Ui, app: &App, row: &Row, wide: f32) -> Vec<Vec<ScriptKind>> {
    let Some(of) = row.of() else { return Vec::new() };
    let kinds = offered(app, of).iter().map(|&kind| (kind, width(ui, kind)));
    lines(kinds, wide - row.left_of_results() + PAD)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ScriptKind::{Analysis, Highlight, TimeSeries};

    #[test]
    fn what_can_be_added_is_side_by_side_where_there_is_room() {
        let all = [(TimeSeries, 90.0), (Analysis, 70.0), (Highlight, 80.0)];
        let of = |room| lines(all.into_iter(), room);
        assert_eq!(of(240.0), [vec![TimeSeries, Analysis, Highlight]]);
        assert_eq!(of(200.0), [vec![TimeSeries, Analysis], vec![Highlight]]);
        assert_eq!(of(20.0), [vec![TimeSeries], vec![Analysis], vec![Highlight]]);
        assert!(lines(std::iter::empty(), 240.0).is_empty());
    }

    #[test]
    fn a_line_is_a_row_or_under_one() {
        let open =
            |row, n| Open { of: MadeOf::File(row as u32), row, lines: vec![vec![Analysis]; n] };
        let adds = Adds { open: vec![open(1, 1), open(2, 2)], rests: None };
        assert_eq!(adds.total(4), 7);
        let all: Vec<At> = (0..7).map(|line| adds.at(line)).collect();
        use At::{Adds as Of, Row};
        assert_eq!(all, [Row(0), Row(1), Of(0, 0), Row(2), Of(1, 0), Of(1, 1), Row(3)]);
        assert_eq!([2, 3, 5, 6].map(|line| adds.row_at(line)), [1, 2, 2, 3]);
    }

    #[test]
    fn closed_what_is_seen_first_stays_where_it_is() {
        let open = |row| Open { of: MadeOf::File(row as u32), row, lines: vec![vec![Analysis]] };
        let adds = || Adds { open: vec![open(1), open(5)], rests: None };
        let close = |offset| adds().close(Seen { offset, tall: 100.0 });
        assert_eq!(close(0.0), Some(0.0));
        assert_eq!(close(4.0 * ROW_H), Some(3.0 * ROW_H));
        assert_eq!(close(10.0 * ROW_H), Some(8.0 * ROW_H));
        assert_eq!(Adds::default().close(Seen { offset: 9.0, tall: 100.0 }), None);
    }
}
