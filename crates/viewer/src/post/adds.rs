//! What can be added to a series, a group or a file, in lines of their own right under its row in
//! the tree: there while the row is the one that is selected, and what follows is moved down for them.
//!
//! Where the lines of the row that was selected before are above it, the list is scrolled by as much
//! as they were, so that what is clicked stays under the pointer. Where it cannot be scrolled so far
//! the row moves up, but only once a second click would not be on it any more.

use std::time::Duration;

use egui::{vec2, CornerRadius, Id, Rect, Sense, Ui, Vec2};

use super::ui::script_menu;
use super::{MadeOf, ScriptKind};
use crate::app::{Action, App};
use crate::carbon::{self, Hint, Icon};
use crate::tree::{Row, MARK_W, ROW_H};

/// How long after a click a second one may still be meant for the same row, a little more than egui
/// has it: until then the row stays where it is.
const TWICE: f64 = 0.35;

/// What is around the icon and the name of what can be added.
const PAD: f32 = 2.0;
const ICON: f32 = 16.0;
const END: f32 = 6.0;

/// The row that has what can be added to it under it, in as many lines as it takes: none where there
/// is nothing.
#[derive(Clone, Debug, PartialEq)]
struct Open {
    of: MadeOf,
    /// Which of the rows it is.
    row: usize,
    lines: Vec<Vec<ScriptKind>>,
}

/// Where in the tree there are such lines.
#[derive(Clone, Debug, Default)]
pub struct Adds {
    open: Option<Open>,
    /// What was selected and has none yet, and when it gets them.
    next: Option<(MadeOf, f64)>,
    /// When all of what was opened is to be in sight.
    reveal: Option<f64>,
    /// Whether the pointer is on the row or on one of its lines.
    lit: bool,
}

/// What is in a line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Row(usize),
    /// A line of what can be added.
    Adds(usize),
}

/// How far the list is scrolled, and how much of it is seen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    pub offset: f32,
    pub tall: f32,
}

/// What can be added to something in the tab that is open, as a script takes it.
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
        TimeSeries if app.on_a_page() => &[TimeSeries, Analysis, Highlight],
        // Of these two is what the plots over time and the map show.
        TimeSeries => &[TimeSeries, Highlight],
        // It is not over time, and neither is what is made of it.
        Analysis if app.on_a_page() => &[Analysis, Highlight],
        Analysis | Highlight | Kpi => &[],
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
    /// Go by the rows as they are now and by which of them is selected, in a list so wide; how far
    /// the list is to be scrolled for what is clicked to stay where it is, if that is another way
    /// than it is.
    pub fn refresh(
        &mut self,
        ui: &Ui,
        app: &App,
        rows: &[Row],
        wide: f32,
        seen: Seen,
    ) -> Option<f32> {
        let row_of = |of: MadeOf| rows.iter().position(|row| row.of() == Some(of));
        // Looked for only where it is another row than it was: there may be very many.
        let there = |open: &Open| rows.get(open.row).and_then(Row::of) == Some(open.of);
        let was = self.open.take().and_then(|open| match there(&open) {
            true => Some(open),
            false => Some(Open { row: row_of(open.of)?, ..open }),
        });
        let of = app.selection.of();
        let is = of.and_then(|of| {
            let row = was.as_ref().filter(|was| was.of == of).map(|was| was.row);
            let row = row.or_else(|| row_of(of))?;
            Some(Open { of, row, lines: lines_of(ui, app, &rows[row], wide) })
        });
        self.change(was, is, seen, ui.input(|i| i.time))
    }

    /// Have the lines of another row, now or in a while.
    fn change(&mut self, was: Option<Open>, is: Option<Open>, seen: Seen, now: f64) -> Option<f32> {
        let next = is.as_ref().map(|open| open.of);
        if was.as_ref().map(|open| open.of) == next {
            (self.open, self.next) = (is, None);
            return None;
        }
        // Of what is above it so much goes.
        let above = was.as_ref().filter(|was| is.as_ref().is_some_and(|is| was.row < is.row));
        let gone = above.map_or(0, |was| was.lines.len()) as f32 * ROW_H;
        if let Some(of) = next.filter(|_| gone > seen.offset) {
            let at = self.next.filter(|(which, _)| *which == of).map_or(now + TWICE, |(_, at)| at);
            if now < at {
                (self.open, self.next) = (was, Some((of, at)));
                return None;
            }
        }
        self.reveal = is.is_some().then_some(now + TWICE);
        (self.open, self.next) = (is, None);
        (gone > 0.0).then_some((seen.offset - gone).max(0.0))
    }

    /// How many lines the list has with so many rows.
    pub fn total(&self, rows: usize) -> usize {
        rows + self.open.as_ref().map_or(0, |open| open.lines.len())
    }

    pub fn at(&self, line: usize) -> At {
        match &self.open {
            Some(open) if line > open.row => match line - open.row - 1 {
                n if n < open.lines.len() => At::Adds(n),
                n => At::Row(open.row + 1 + n - open.lines.len()),
            },
            _ => At::Row(line),
        }
    }

    /// What has such lines, where the pointer is on it or on one of these: it is one with them.
    pub fn lit(&self) -> Option<MadeOf> {
        self.open.as_ref().filter(|_| self.lit).map(|open| open.of)
    }

    /// See what the pointer is on: `on` is the line, if it is in the list. How far the list is to
    /// be scrolled then, if that is another way than it is.
    pub fn follow(&mut self, ui: &Ui, on: Option<usize>, seen: Seen) -> Option<f32> {
        self.lit = on.is_some_and(|line| match self.at(line) {
            At::Row(row) => self.open.as_ref().is_some_and(|open| open.row == row),
            At::Adds(_) => true,
        });
        // While there is a menu of one, or something is dragged, all stays as it is.
        if egui::Popup::is_any_open(ui.ctx()) || ui.input(|i| i.pointer.any_down()) {
            return None;
        }
        let now = ui.input(|i| i.time);
        let next = [self.next.map(|(_, at)| at), self.reveal].into_iter().flatten();
        if let Some(at) = next.reduce(f64::min).filter(|at| *at > now) {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(at - now));
        }
        if self.reveal? > now {
            return None;
        }
        self.reveal = None;
        let open = self.open.as_ref()?;
        let row = open.row as f32 * ROW_H;
        // Not where the row itself is out of sight: it was selected in a plot.
        let bottom = row + (1 + open.lines.len()) as f32 * ROW_H;
        let sees = row >= seen.offset - ROW_H && row < seen.offset + seen.tall;
        (sees && bottom > seen.offset + seen.tall).then_some(bottom - seen.tall)
    }

    /// Draw one of the lines, in line with what was made from the same.
    pub fn show(&self, ui: &Ui, app: &App, rows: &[Row], line: usize, rect: Rect, out: &mut Added) {
        let Some(open) = &self.open else { return };
        let t = carbon::of(ui);
        let of = open.of;
        // One with its row, which is the one that is selected, or was until just now.
        let ground = match (app.selection.of() == Some(of), self.lit) {
            (true, true) => t.layer_selected_hover_01,
            (true, false) => t.layer_selected_01,
            (false, _) => t.layer_01,
        };
        ui.painter().rect_filled(rect, CornerRadius::ZERO, ground);
        if app.selection.of() == Some(of) {
            let mark = rect.with_max_x(rect.left() + MARK_W);
            ui.painter().rect_filled(mark, CornerRadius::ZERO, t.interactive);
        }
        let mut x = rect.left() + rows[open.row].left_of_results() - PAD;
        for &kind in &open.lines[line] {
            let size = vec2(width(ui, kind), rect.height());
            let button = Rect::from_min_size(egui::pos2(x, rect.top()), size);
            x += size.x;
            let response = ui.interact(button, Id::unique(("add to", of, kind)), Sense::click());
            let opened =
                egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
            let hot = response.hovered() || opened;
            let ground = if hot { t.layer_active_01 } else { ground };
            let ink = kind.ink_on(ground);
            if hot {
                ui.painter().rect_filled(button, CornerRadius::ZERO, ground);
            }
            let icon = Rect::from_center_size(
                egui::pos2(button.left() + PAD + ICON / 2.0, button.center().y),
                Vec2::splat(ICON),
            );
            carbon::paint_icon(ui.painter(), icon, Icon::Add, ink);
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
            out.adds.push((kind, button));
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

    fn open(row: usize, n: usize) -> Option<Open> {
        Some(Open { of: MadeOf::File(row as u32), row, lines: vec![vec![Analysis]; n] })
    }

    #[test]
    fn a_line_is_a_row_or_under_one() {
        use At::{Adds as Of, Row};
        let adds = Adds { open: open(1, 2), ..Adds::default() };
        assert_eq!(adds.total(4), 6);
        let all: Vec<At> = (0..6).map(|line| adds.at(line)).collect();
        assert_eq!(all, [Row(0), Row(1), Of(0), Of(1), Row(2), Row(3)]);
        assert_eq!(Adds::default().at(3), Row(3));
    }

    /// Where the top of a row is in what is seen.
    fn top(adds: &Adds, row: usize, offset: f32) -> f32 {
        let line = (0..99).find(|line| adds.at(*line) == At::Row(row)).unwrap();
        line as f32 * ROW_H - offset
    }

    #[test]
    fn what_is_clicked_stays_where_it_is_as_long_as_it_may_be_clicked_twice() {
        for from in [0.0, 10.0, 1.5 * ROW_H, 9.0 * ROW_H] {
            let none = || open(7, 0);
            for (a, b) in [
                (open(3, 2), open(7, 1)),
                (open(3, 2), none()),
                (open(7, 1), open(3, 2)),
                (none(), open(3, 2)),
                (None, open(4, 1)),
            ] {
                let mut adds = Adds { open: a.clone(), ..Adds::default() };
                let row = b.as_ref().unwrap().row;
                let before = top(&adds, row, from);
                let seen = Seen { offset: from, tall: 200.0 };
                let mut offset = from;
                for now in [1.0, 1.0 + TWICE / 2.0] {
                    let was = adds.open.clone();
                    offset = adds.change(was, b.clone(), seen, now).unwrap_or(offset);
                    assert_eq!(top(&adds, row, offset), before, "{a:?} from {from}");
                }
                // It is open by then, wherever it can stay, and everywhere a little later.
                let stays = row == 3 || a.is_none() || from >= 2.0 * ROW_H;
                assert_eq!(adds.open == b, stays);
                let was = adds.open.clone();
                offset = adds.change(was, b.clone(), seen, 1.1 + TWICE).unwrap_or(offset);
                assert_eq!((&adds.open, adds.next), (&b, None));
                let moved = before - top(&adds, row, offset);
                assert_eq!(moved, if stays { 0.0 } else { 2.0 * ROW_H - from });
            }
        }
    }
}
