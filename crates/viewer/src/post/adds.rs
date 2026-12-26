//! What can be added to a series, a group or a file, in lines of their own right under its row in
//! the tree: there while the row is the one that is selected, and what follows is moved down for them.
//!
//! Where the lines of the row that was selected before are above it, the list is scrolled by as much
//! as they were, so that what is clicked stays under the pointer. Where it cannot be scrolled so far
//! the row moves up at once. A second click right after the first is meant for it all the same, and
//! not for what is under the pointer by then.

use egui::{vec2, CornerRadius, Id, Pos2, Rect, Sense, Ui, Vec2};

use super::ui::{script_menu, ScriptMenu};
use super::{MadeOf, Order, ScriptKind};
use crate::app::{Action, App};
use crate::carbon::{self, Hint, Icon};
use crate::tr;
use crate::tree::{Row, RowOf, MARK_W, ROW_H};

/// How near to the first click a second one is to be, to either side.
const BY: f32 = 6.0;

/// What is around the icon and the name of what can be added.
const PAD: f32 = 2.0;
const ICON: f32 = 16.0;
const END: f32 = 6.0;

/// The row that has what can be added to it under it, in as many lines as it takes: none where there
/// is nothing.
#[derive(Clone, Debug, PartialEq)]
struct Open {
    of: RowOf,
    /// Which of the rows it is.
    row: usize,
    lines: Vec<Vec<ScriptKind>>,
}

/// Where in the tree there are such lines.
#[derive(Clone, Debug, Default)]
pub struct Adds {
    open: Option<Open>,
    /// Whether all of what was opened is to be brought into sight.
    reveal: bool,
    /// What went from under the pointer when it was clicked.
    left: Option<Left>,
    /// Whether the pointer is on the row or on one of its lines.
    lit: bool,
}

/// Where a row was clicked that is not there any more, and until when a second click there is meant
/// for it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Left {
    of: RowOf,
    at: Pos2,
    until: f64,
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
    if !app.can_process(of) {
        return &[];
    }
    if of.series().is_none() {
        return if kpis { &[Kpi] } else { &[Highlight] };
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

/// The same for a row; of one that has the series of several files under it what can be added to the
/// first of those that it stands for.
fn offered_to(app: &App, row: &Row) -> &'static [ScriptKind] {
    let of = match row {
        Row::Named { depth, below, .. } => {
            app.sources_of(&app.tree.leaves[below.clone()], *depth).next()
        }
        _ => row.of(),
    };
    of.map_or(&[], |of| offered(app, of))
}

fn hint(kind: ScriptKind) -> &'static str {
    match kind {
        ScriptKind::TimeSeries => tr!("post-add-series.hint"),
        ScriptKind::Analysis => tr!("post-add-analysis.hint"),
        ScriptKind::Highlight => tr!("post-add-highlights.hint"),
        ScriptKind::Kpi => tr!("post-add-kpis.hint"),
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
        let row_of = |of: RowOf| rows.iter().position(|row| row.is() == Some(of));
        // Looked for only where it is another row than it was: there may be very many.
        let there = |open: &Open| rows.get(open.row).and_then(Row::is) == Some(open.of);
        let was = self.open.take().and_then(|open| match there(&open) {
            true => Some(open),
            false => Some(Open { row: row_of(open.of)?, ..open }),
        });
        let of = app.picked_row();
        let is = of.and_then(|of| {
            let row = was.as_ref().filter(|was| was.of == of).map(|was| was.row);
            let row = row.or_else(|| row_of(of))?;
            Some(Open { of, row, lines: lines_of(ui, app, &rows[row], wide) })
        });
        let (to, moves) = self.change(was, is, seen);
        if moves {
            self.leaves(ui);
        }
        to
    }

    /// Have the lines of another row, and say how far the list is to be scrolled for that, and whether
    /// the row is somewhere else even so.
    fn change(&mut self, was: Option<Open>, is: Option<Open>, seen: Seen) -> (Option<f32>, bool) {
        if was.as_ref().map(|open| open.of) == is.as_ref().map(|open| open.of) {
            self.open = is;
            return (None, false);
        }
        // Of what is above it so much goes.
        let above = was.as_ref().filter(|was| is.as_ref().is_some_and(|is| was.row < is.row));
        let gone = above.map_or(0, |was| was.lines.len()) as f32 * ROW_H;
        self.reveal = is.is_some();
        self.open = is;
        ((gone > 0.0).then_some((seen.offset - gone).max(0.0)), gone > seen.offset)
    }

    /// The row that is open goes from where the pointer is: for as long as a second click may follow,
    /// it is still there for that.
    fn leaves(&mut self, ui: &Ui) {
        let delay = ui.options(|o| o.input_options.max_double_click_delay);
        let at = ui.input(|i| i.pointer.latest_pos());
        let left = self.open.as_ref().zip(at);
        let until = ui.input(|i| i.time) + delay;
        self.left = left.map(|(open, at)| Left { of: open.of, at, until });
    }

    /// What was clicked twice, though it is somewhere else by now. To be asked over the rows once these
    /// are drawn: what is under the pointer then is not what was meant.
    pub fn twice(&mut self, ui: &Ui) -> Option<RowOf> {
        let left = self.left?;
        let there = Rect::from_center_size(left.at, Vec2::splat(2.0 * BY));
        let (now, at) = ui.input(|i| (i.time, i.pointer.latest_pos()));
        if now > left.until || !at.is_some_and(|at| there.contains(at)) {
            self.left = None;
            return None;
        }
        let response = ui.interact(there, Id::unique("clicked and gone"), Sense::click());
        let twice = response.double_clicked();
        if twice {
            self.left = None;
        }
        twice.then_some(left.of)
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
    pub fn lit(&self) -> Option<RowOf> {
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
        if !std::mem::take(&mut self.reveal) {
            return None;
        }
        let open = self.open.as_ref()?;
        let row = open.row as f32 * ROW_H;
        // Not where the row itself is out of sight: it was selected in a plot.
        let bottom = row + (1 + open.lines.len()) as f32 * ROW_H;
        let sees = row >= seen.offset - ROW_H && row < seen.offset + seen.tall;
        let to = (sees && bottom > seen.offset + seen.tall).then_some(bottom - seen.tall);
        if to.is_some() && self.left.is_none() {
            self.leaves(ui);
        }
        to
    }

    /// Draw one of the lines, in line with what was made from the same.
    pub fn show(&self, ui: &Ui, app: &App, rows: &[Row], line: usize, rect: Rect, out: &mut Added) {
        let Some(open) = &self.open else { return };
        let t = carbon::of(ui);
        let of = open.of;
        // One with its row, which is the one that is selected, or was until just now.
        let ground = match (app.picked_row() == Some(of), self.lit) {
            (true, true) => t.layer_selected_hover_01,
            (true, false) => t.layer_selected_01,
            (false, _) => t.layer_01,
        };
        ui.painter().rect_filled(rect, CornerRadius::ZERO, ground);
        if app.picked_row() == Some(of) {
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
            let shown =
                carbon::menu(&response).show(|ui| menu(ui, app, &rows[open.row], kind, out));
            if let Some(menu) = shown.and_then(|shown| shown.inner) {
                out.menu = Some((menu.items, menu.says));
            }
            response.hint(hint(kind));
        }
    }
}

/// The scripts of a kind for a row. Where that stands for several what is picked is made of each.
fn menu(
    ui: &mut Ui,
    app: &App,
    row: &Row,
    kind: ScriptKind,
    out: &mut Added,
) -> Option<ScriptMenu> {
    let Row::Named { depth, below, .. } = row else {
        return Some(script_menu(ui, app, row.of()?, Some(kind), &mut out.acts));
    };
    let mut sources = app.sources_of(&app.tree.leaves[below.clone()], *depth);
    let first = sources.next()?;
    let mut acts = Vec::new();
    let menu = script_menu(ui, app, first, Some(kind), &mut acts);
    out.acts.extend(acts.into_iter().map(|act| match act {
        Action::AddResult(_, script) => Action::AddOrders(
            app.orders_beside(&Order::new(first, &script), sources.by_ref().collect()),
        ),
        Action::DeriveDialog(_, kind) => {
            Action::DeriveDialogFor(std::iter::once(first).chain(sources.by_ref()).collect(), kind)
        }
        act => act,
    }));
    Some(menu)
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
    let kinds = offered_to(app, row).iter().map(|&kind| (kind, width(ui, kind)));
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
        Some(Open { of: MadeOf::File(row as u32).into(), row, lines: vec![vec![Analysis]; n] })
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
    fn what_is_clicked_is_open_at_once_and_stays_where_it_can() {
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
                let (to, moves) = adds.change(a.clone(), b.clone(), seen);
                assert_eq!(adds.open, b, "{a:?} from {from}");
                // What the list cannot be scrolled by the row moves, and that is said.
                let stays = row == 3 || a.is_none() || from >= 2.0 * ROW_H;
                let moved = before - top(&adds, row, to.unwrap_or(from));
                assert_eq!(moved, if stays { 0.0 } else { 2.0 * ROW_H - from });
                assert_eq!(moves, !stays);
                // Nothing comes after that.
                assert_eq!(adds.change(b.clone(), b.clone(), seen), (None, false));
            }
        }
    }
}
