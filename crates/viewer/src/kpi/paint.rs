//! A table of KPIs as it is painted: Carbon's data table, in the window and in a picture. Its header
//! and the labels of its rows stay where they are while the rest is scrolled.
//!
//! As Carbon has it, all of it begins at the left of its column, numbers too, and it is as wide as
//! the room it is in. The arrow of a column is at the right end of its header: always there where the
//! rows are sorted by it, and in any other only under the pointer.

use std::ops::Range;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Context, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

use super::table::{self, value, written, Key, Sorted, State, Table, CUT};
use crate::carbon::{self, Severity, Sorting, Tokens, SORT_ICON};
use crate::names::{Name, WITHIN};
use crate::tr;
use crate::units::shown;

/// Carbon's small rows, and its header as tall as they are.
pub const ROW_H: f32 = 32.0;
pub const HEAD_H: f32 = 32.0;
/// What a cell's text is inset by.
pub(super) const PAD: f32 = 16.0;
/// The colour of a row before its label, and what is between the two.
const DOT: f32 = 8.0;
const DOT_GAP: f32 = 8.0;
/// What is beside the arrow of a header, at its left and at its right.
const SORT_PAD: f32 = 8.0;
/// The room of that, in place of the inset at the right.
const SORT: f32 = SORT_ICON + 2.0 * SORT_PAD;
/// Labels and columns are no narrower and no wider than that by what is in them.
const LABEL: [f32; 2] = [160.0, 360.0];
const COLUMN: [f32; 2] = [88.0, 280.0];
/// The room to say why there is nothing.
const BESIDE: f32 = 240.0;
const BESIDE_LEAST: f32 = 120.0;
/// The edge of what all values are relative to.
const EDGE: f32 = 3.0;

/// What stands where a KPI has no value.
pub const EMPTY: &str = "–";

/// How wide the labels and the columns are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Widths {
    pub label: f32,
    pub columns: Vec<f32>,
    /// Where there are no columns, as nothing was made yet: the room to say why.
    pub beside: f32,
}

fn width(ctx: &Context, job: LayoutJob) -> f32 {
    ctx.fonts_mut(|f| f.layout_job(job).size().x).ceil()
}

fn plain(text: &str, font: &FontId, ink: Color32) -> LayoutJob {
    LayoutJob::simple_singleline(text.to_owned(), font.clone(), ink)
}

/// A label in one line of `font`, cut to `room`: what was left out and what is between its parts
/// steps back.
pub(super) fn label_job(
    ctx: &Context,
    name: &Name,
    font: &FontId,
    room: f32,
    inks: [Color32; 2],
) -> LayoutJob {
    let name = name.fitted(ctx, font, room);
    let mut faint: Vec<Range<usize>> = Vec::new();
    for sign in [CUT, WITHIN] {
        faint.extend(name.text().match_indices(sign).map(|(i, _)| i..i + sign.len()));
    }
    faint.sort_unstable_by_key(|r| r.start);
    name.marked(&faint, TextFormat::simple(font.clone(), inks[0]), |f| f.color = inks[1])
}

/// The name of a column and its unit, cut to `room`.
fn head_job(ctx: &Context, c: &table::Column, room: f32, inks: [Color32; 2]) -> LayoutJob {
    let font = carbon::semibold(carbon::BODY);
    let unit = match c.unit() {
        "" => String::new(),
        unit => format!("[{}]", shown(unit)),
    };
    let small = carbon::sans(carbon::LABEL);
    let gap = if unit.is_empty() { 0.0 } else { 4.0 };
    let wide = width(ctx, plain(&unit, &small, inks[1])) + gap;
    let name = Name::plain(c.name.as_str()).fitted(ctx, &font, (room - wide).max(16.0));
    let mut job = name.job(&font, inks[0]);
    if !unit.is_empty() {
        job.append(&unit, gap, TextFormat::simple(small, inks[1]));
    }
    job
}

/// A value, and after it the unit that is only of it.
fn value_job(text: &str, unit: &str, font: &FontId, inks: [Color32; 2]) -> LayoutJob {
    let mut job = plain(text, font, inks[0]);
    if !unit.is_empty() {
        let small = FontId::new(carbon::LABEL, font.family.clone());
        job.append(&shown(unit), 4.0, TextFormat::simple(small, inks[1]));
    }
    job
}

impl Widths {
    /// As wide as what is in them needs.
    pub fn of(ctx: &Context, table: &Table) -> Widths {
        let ink = Color32::WHITE;
        let font = carbon::sans(carbon::BODY);
        let heavy = carbon::semibold(carbon::BODY);
        let label = |name: &Name, font: &FontId| width(ctx, name.job(font, ink));
        let own = |r: &table::Row| {
            let ai = if r.ai { carbon::AI_MINI + DOT_GAP } else { 0.0 };
            label(&written(&r.label).without_ai(), &font) + ai + DOT + DOT_GAP + PAD
        };
        let corner = label(&written(&table.corner), &heavy) + SORT;
        let wide = table.rows.iter().map(own).fold(corner, f32::max) + PAD;
        // Digits are all as wide as one another: only the longest text there is has to be measured.
        let size = |text: &String| {
            text.chars().map(|c| if c.is_ascii_digit() { 2 } else { 1 }).sum::<usize>()
        };
        let columns = table.columns.iter().enumerate().map(|(i, c)| {
            // By the unit beside them, if there is one.
            let mut longest: Vec<(&str, String)> = Vec::new();
            for (r, row) in table.rows.iter().enumerate() {
                let Some(text) = row.cells[i].map(value) else { continue };
                let unit = table.unit_beside(r, i);
                match longest.iter_mut().find(|(of, _)| *of == unit) {
                    Some((_, long)) if size(long) < size(&text) => *long = text,
                    Some(_) => {}
                    None => longest.push((unit, text)),
                }
            }
            let wide =
                |(unit, text): &(&str, String)| width(ctx, value_job(text, unit, &font, [ink; 2]));
            let value = longest.iter().map(wide).fold(0.0, f32::max);
            // The name and the unit are each measured in whole pixels when they are fitted.
            let head = width(ctx, head_job(ctx, c, COLUMN[1], [ink; 2])) + 1.0 + SORT;
            ((value + PAD).max(head) + PAD).clamp(COLUMN[0], COLUMN[1])
        });
        let beside = if table.columns.is_empty() { BESIDE } else { 0.0 };
        Widths { label: wide.clamp(LABEL[0], LABEL[1]), columns: columns.collect(), beside }
    }

    pub fn all(&self) -> f32 {
        self.label + self.columns.iter().sum::<f32>() + self.beside
    }

    /// All of `room` wide, if it is not wider than that by itself. What is left over goes to the
    /// labels and the columns by how wide they are, as in a table of a browser.
    pub fn filling(&self, room: f32) -> Widths {
        let more = (room - self.all()).max(0.0);
        if self.columns.is_empty() {
            return Widths { beside: self.beside + more, ..self.clone() };
        }
        let by = more / self.all();
        let columns: Vec<f32> = self.columns.iter().map(|w| (w * (1.0 + by)).floor()).collect();
        // The labels have what the rounding leaves, for it to be all of the room.
        let taken = columns.iter().sum::<f32>();
        let label = if more > 0.0 { room - taken } else { self.label };
        Widths { label, columns, beside: 0.0 }
    }

    /// The same in the window: in a narrow one the labels leave some of the room to the values.
    pub fn in_room(&self, room: f32) -> Widths {
        let label = self.label.min((room * 0.6).max(LABEL[0]));
        let beside = self.beside.min(BESIDE_LEAST);
        Widths { label, beside, columns: self.columns.clone() }.filling(room)
    }
}

/// Where a table is, and how far it is scrolled.
#[derive(Clone, Debug)]
pub struct Frame {
    pub at: Rect,
    pub scroll: Vec2,
    pub widths: Widths,
}

/// How tall a table of so many rows is.
pub fn height(rows: usize) -> f32 {
    HEAD_H + rows as f32 * ROW_H
}

impl Frame {
    /// The room of the values: right of the labels, and below the header.
    pub fn values(&self) -> Rect {
        let min = self.at.min + Vec2::new(self.widths.label, HEAD_H);
        Rect::from_min_max(min.min(self.at.max), self.at.max)
    }

    pub fn corner(&self) -> Rect {
        Rect::from_min_size(self.at.min, Vec2::new(self.widths.label, HEAD_H)).intersect(self.at)
    }

    fn across(&self, column: usize) -> egui::Rangef {
        let left: f32 = self.widths.columns[..column].iter().sum();
        let left = self.at.left() + self.widths.label - self.scroll.x + left;
        egui::Rangef::new(left, left + self.widths.columns[column])
    }

    fn down(&self, row: usize) -> egui::Rangef {
        let top = self.at.top() + HEAD_H - self.scroll.y + row as f32 * ROW_H;
        egui::Rangef::new(top, top + ROW_H)
    }

    pub fn head(&self, column: usize) -> Rect {
        let top = self.at.top();
        Rect::from_x_y_ranges(self.across(column), top..=top + HEAD_H)
    }

    pub fn label(&self, row: usize) -> Rect {
        let left = self.at.left();
        Rect::from_x_y_ranges(left..=left + self.widths.label, self.down(row))
    }

    pub fn cell(&self, row: usize, column: usize) -> Rect {
        Rect::from_x_y_ranges(self.across(column), self.down(row))
    }

    /// Those of `n` rows that are in sight.
    pub fn rows(&self, n: usize) -> Range<usize> {
        let high = (self.at.height() - HEAD_H).max(0.0);
        let first = (self.scroll.y / ROW_H).floor().max(0.0) as usize;
        let end = ((self.scroll.y + high) / ROW_H).ceil().max(0.0) as usize;
        first.min(n)..end.min(n)
    }

    pub fn columns(&self) -> impl Iterator<Item = usize> + '_ {
        let sight = self.values().x_range();
        (0..self.widths.columns.len()).filter(move |&c| self.across(c).intersects(sight))
    }

    /// The row and the column of the value at `p`.
    pub fn value_at(&self, p: Pos2, rows: usize) -> Option<(usize, usize)> {
        if !self.values().contains(p) {
            return None;
        }
        let row = self.rows(rows).find(|&r| self.down(r).contains(p.y))?;
        Some((row, self.columns().find(|&c| self.across(c).contains(p.x))?))
    }
}

/// What of a table is under the pointer or selected.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hot {
    pub row: Option<usize>,
    pub head: Option<usize>,
    pub corner: bool,
    pub selected: Option<usize>,
    /// It is painted into a picture, which takes no icons.
    pub picture: bool,
}

/// The ground of a header under the pointer, or of one the rows are sorted by, and its arrow.
fn paint_sort(p: &Painter, t: &Tokens, head: Rect, sorted: Option<&Sorted>, hot: bool) {
    let sorting = match sorted {
        Some(sort) if sort.down => Sorting::Down,
        Some(_) => Sorting::Up,
        None if hot => Sorting::Not,
        None => return,
    };
    p.rect_filled(head, CornerRadius::ZERO, t.layer_accent_hover_01);
    let at = Pos2::new(head.right() - SORT_PAD - SORT_ICON / 2.0, head.center().y);
    carbon::paint_sorting(p, at, sorting, t.icon_primary);
}

/// Paint a table where `frame` has it.
pub fn paint(
    p: &Painter,
    t: &Tokens,
    table: &Table,
    sorted: Option<&Sorted>,
    frame: &Frame,
    hot: Hot,
) {
    let whole = Rect::from_min_size(frame.at.min, Vec2::new(frame.widths.all(), frame.at.height()));
    let at = whole.intersect(frame.at);
    let p = &p.with_clip_rect(at.intersect(p.clip_rect()));
    let ctx = p.ctx();
    let font = carbon::sans(carbon::BODY);
    // All that is relative is set in italics.
    let set = if table.mark.is_some() { carbon::italic(&font) } else { font.clone() };
    let middle = |r: Rect, galley: &egui::Galley| r.center().y - galley.size().y / 2.0;
    let lay = |job: LayoutJob| p.ctx().fonts_mut(|f| f.layout_job(job));
    let values = p.with_clip_rect(frame.values().intersect(p.clip_rect()));
    let below = p.with_clip_rect(at.with_min_y(at.top() + HEAD_H).intersect(p.clip_rect()));
    let mark = table.mark;
    let is_mark = |row: Option<usize>, column: Option<usize>| {
        mark.is_some_and(|m| m.row == row && m.column == column)
    };

    // Where an AI had a part in all of it, the whole table is lit as Carbon has it, and else the rows.
    let all_ai = !table.rows.is_empty() && table.rows.iter().all(|row| row.ai);
    let ground_of = |r: usize| match (hot.selected == Some(r), hot.row == Some(r)) {
        (true, true) => t.layer_selected_hover_01,
        (true, false) => t.layer_selected_01,
        (false, true) if table.rows[r].ai => t.ai_aura_hover_background,
        (false, true) => t.layer_hover_01,
        (false, false) => t.layer_01,
    };
    let across = |r: usize| Rect::from_x_y_ranges(at.x_range(), frame.label(r).y_range());
    for r in frame.rows(table.rows.len()) {
        below.rect_filled(across(r), CornerRadius::ZERO, ground_of(r));
        let hovered = hot.row == Some(r) && hot.selected != Some(r);
        match table.rows[r].ai {
            true if hovered => carbon::ai_row(&below, t, across(r), t.ai_aura_hover_start),
            true if !all_ai => carbon::ai_row(&below, t, across(r), t.ai_aura_start_sm),
            _ => {}
        }
    }
    if all_ai {
        below.add(carbon::aura(at, 0.0, t.ai_aura_start));
    }
    for r in frame.rows(table.rows.len()) {
        let row = &table.rows[r];
        let label = frame.label(r);
        let ground = ground_of(r);
        // What stands out has no line under it, but one that parts it from others that do.
        let line = match (hot.selected == Some(r), hot.row == Some(r)) {
            (true, false) if r + 1 < table.rows.len() => t.layer_active_01,
            (false, false) => t.border_subtle_01,
            _ => ground,
        };
        let stands_out = ground != t.layer_01;
        // What all is relative to stands out in a row that does so itself, too.
        let marked = match stands_out {
            false => t.layer_selected_01,
            true => t.layer_selected_hover_01,
        };
        // A whole row in one piece: between two of them there can be a gap.
        let picked = is_mark(Some(r), None);
        if picked {
            below.rect_filled(across(r), CornerRadius::ZERO, marked);
        }
        for c in frame.columns() {
            let cell = frame.cell(r, c);
            let covered = mark.is_some_and(|m| m.covers(r, c));
            if !picked && covered {
                values.rect_filled(cell, CornerRadius::ZERO, marked);
            }
            if !row.there {
                continue;
            }
            let (text, ink) = match row.cells[c] {
                None => (EMPTY.to_owned(), t.text_helper),
                Some(v) if v.is_nan() => (value(v), t.text_helper),
                Some(v) if stands_out || covered => (value(v), t.text_primary),
                Some(v) => (value(v), t.text_secondary),
            };
            let unit = table.unit_beside(r, c);
            let galley = lay(value_job(&text, unit, &set, [ink, t.text_helper]));
            values.galley(Pos2::new(cell.left() + PAD, middle(cell, &galley)), galley, ink);
            if is_mark(Some(r), Some(c)) {
                let edge = Stroke::new(2.0, t.post_kpi);
                values.rect_stroke(cell, CornerRadius::ZERO, edge, StrokeKind::Inside);
            }
        }
        // Why it has no values, over all of its columns.
        let says = match &row.state {
            State::Failed(why) => Some((why.as_str(), t.text_error)),
            State::Waits if !row.there => Some((tr!("info-kpis-waiting"), t.text_secondary)),
            _ => None,
        };
        if let Some((why, ink)) = says {
            let room = frame.values().width() - 2.0 * PAD;
            let line = why.lines().next().unwrap_or_default();
            let galley = lay(Name::plain(line).fitted(ctx, &font, room).job(&font, ink));
            let at = Pos2::new(frame.values().left() + PAD, middle(label, &galley));
            values.galley(at, galley, ink);
        }
        let labels = below.with_clip_rect(label.intersect(below.clip_rect()));
        if picked {
            let edge = label.with_max_x(label.left() + EDGE);
            labels.rect_filled(edge, CornerRadius::ZERO, t.post_kpi);
        }
        let dot = dot_of(label);
        match &row.state {
            State::Failed(_) if hot.picture => {
                labels.circle_filled(dot.center(), DOT / 2.0, t.support_error);
            }
            State::Failed(_) => {
                let (colour, icon, inner) = Severity::Error.look(t);
                let icon_at = Rect::from_center_size(dot.center(), Vec2::splat(16.0));
                carbon::paint_filled(&labels, icon_at, icon, colour, inner);
            }
            State::Waits if !row.there => {}
            _ => {
                let colour = row.colours[usize::from(t.dark)];
                labels.circle_filled(dot.center(), DOT / 2.0, colour);
            }
        }
        let inks = match (picked, stands_out) {
            (true, _) => [t.post_kpi; 2],
            (_, true) => [t.text_primary, t.text_helper],
            _ => [t.text_secondary, t.text_helper],
        };
        let mut left = dot.right() + DOT_GAP;
        let mut name = written(&row.label);
        if row.ai {
            carbon::paint_ai_label(&labels, t, ai_label_of(label), false);
            left = ai_label_of(label).right() + DOT_GAP;
            name = name.without_ai();
        }
        let galley = lay(label_job(ctx, &name, &font, label.right() - PAD - left, inks));
        labels.galley(Pos2::new(left, middle(label, &galley)), galley, inks[0]);
        below.hline(at.x_range(), label.bottom() - 0.5, Stroke::new(1.0, line));
    }

    // The header, over what is scrolled under it.
    let head = at.with_max_y(at.top() + HEAD_H);
    p.rect_filled(head, CornerRadius::ZERO, t.layer_accent_01);
    let heads = p.with_clip_rect(head.with_min_x(frame.values().left()).intersect(p.clip_rect()));
    for c in frame.columns() {
        let rect = frame.head(c);
        let picked = is_mark(None, Some(c));
        let column = &table.columns[c];
        let sort =
            sorted.filter(|s| matches!(&s.by, Key::Column(name) if name == column.name.original()));
        if picked {
            heads.rect_filled(rect, CornerRadius::ZERO, t.layer_accent_hover_01);
        }
        paint_sort(&heads, t, rect, sort, hot.head == Some(c));
        if picked {
            let edge = rect.with_max_y(rect.top() + EDGE);
            heads.rect_filled(edge, CornerRadius::ZERO, t.post_kpi);
        }
        let ink = if picked { t.post_kpi } else { t.text_primary };
        let room = rect.width() - PAD - SORT;
        let galley = lay(head_job(ctx, column, room, [ink, t.text_secondary]));
        heads.galley(Pos2::new(rect.left() + PAD, middle(rect, &galley)), galley, ink);
    }
    let corner = frame.corner();
    let corners = p.with_clip_rect(corner.intersect(p.clip_rect()));
    paint_sort(&corners, t, corner, sorted.filter(|s| s.by == Key::Label), hot.corner);
    let name = match table.corner.is_empty() {
        true => Name::plain(tr!("kpi-path")),
        false => written(&table.corner),
    };
    let heavy = carbon::semibold(carbon::BODY);
    let inks = [t.text_primary, t.text_helper];
    let galley = lay(label_job(ctx, &name, &heavy, corner.width() - PAD - SORT, inks));
    corners.galley(Pos2::new(corner.left() + PAD, middle(corner, &galley)), galley, inks[0]);
    // Between the labels and what is scrolled past them.
    if frame.scroll.x > 0.0 {
        p.vline(corner.right() - 0.5, at.y_range(), Stroke::new(1.0, t.border_strong_01));
    }
    if all_ai {
        p.add(carbon::ai_edge(at, 0.0, t));
    }
}

/// Where the AI label of a row is, if it has one: between its colour and its name.
pub fn ai_label_of(label: Rect) -> Rect {
    let at = Pos2::new(dot_of(label).right() + DOT_GAP, label.center().y - carbon::AI_MINI / 2.0);
    Rect::from_min_size(at, Vec2::splat(carbon::AI_MINI))
}

/// Where the colour of a row is, or what is there instead.
pub fn dot_of(label: Rect) -> Rect {
    let at = Pos2::new(label.left() + PAD + DOT / 2.0, label.center().y);
    Rect::from_center_size(at, Vec2::splat(DOT))
}

#[cfg(test)]
mod tests {
    use egui::Shape;

    use super::super::charts::tests::{painter, table, Said, RUNS};
    use super::super::table::View;
    use super::*;

    const ROOM: Rect = Rect { min: Pos2::new(10.0, 20.0), max: Pos2::new(910.0, 320.0) };

    /// The texts of a painted table: where each begins, what it says and in which colour.
    fn texts(view: &View, hot: Hot) -> (Frame, Vec<(Pos2, String, Color32)>) {
        let (ctx, table) = (painter(), table(&RUNS, view));
        let widths = Widths::of(&ctx, &table).in_room(ROOM.width());
        let frame = Frame { at: ROOM, scroll: Vec2::ZERO, widths };
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let p = ui.painter().with_clip_rect(Rect::EVERYTHING);
            paint(&p, &carbon::WHITE, &table, view.sorted.as_ref(), &frame, hot);
        });
        let of = |s: &egui::epaint::ClippedShape| match &s.shape {
            Shape::Text(t) => Some((t.pos, t.galley.text().to_owned(), t.fallback_color)),
            _ => None,
        };
        let found = output.shapes.iter().filter_map(of).collect();
        output.drop_without_applying_deltas();
        (frame, found)
    }

    #[test]
    fn a_column_is_as_wide_as_its_whole_name_needs() {
        let ctx = painter();
        let named: [Said; 1] =
            [("one", &[("Low", 1.0, "km"), ("Standard deviation", 2.0, "km/h"), ("RMS", 3.0, "")])];
        let table = table(&named, &View::default());
        let widths = Widths::of(&ctx, &table);
        for (c, wide) in table.columns.iter().zip(&widths.columns) {
            let job = head_job(&ctx, c, wide - PAD - SORT, [Color32::WHITE; 2]);
            assert!(job.text.starts_with(&*c.name), "{} in {wide}", job.text);
        }
    }

    #[test]
    fn a_table_is_as_wide_as_its_room() {
        let ctx = painter();
        let widths = Widths::of(&ctx, &table(&RUNS, &View::default()));
        for room in [widths.all(), 700.0, 1234.5, 3000.0] {
            assert!((widths.in_room(room).all() - room).abs() < 0.01, "{room}");
            assert!((widths.filling(room).all() - room).abs() < 0.01, "{room}");
        }
        // One that needs more is scrolled, and its labels leave some of the room to the values.
        let narrow = widths.in_room(300.0);
        assert!(narrow.all() > 300.0 && narrow.label <= 180.0, "{narrow:?}");
        assert_eq!(narrow.columns, widths.columns);
        // Where nothing was made there is only why: that is not scrolled.
        let none = Widths { label: 300.0, columns: Vec::new(), beside: BESIDE };
        assert_eq!(none.in_room(357.0).all(), 357.0);
    }

    #[test]
    fn all_of_a_column_begins_at_its_left_and_a_row_under_the_pointer_stands_out() {
        let t = &carbon::WHITE;
        let (frame, texts) = texts(&View::default(), Hot { row: Some(1), ..Hot::default() });
        for c in 0..3 {
            let left = frame.head(c).left() + PAD;
            let there = texts.iter().filter(|(at, ..)| (at.x - left).abs() < 0.01).count();
            assert_eq!(there, 4, "the name and three values of column {c}: {texts:?}");
        }
        for (r, says) in [(0, "30"), (1, "45"), (2, "0")] {
            let ink = if r == 1 { t.text_primary } else { t.text_secondary };
            let row = frame.label(r).y_range();
            let found = texts.iter().find(|(at, text, _)| text == says && row.contains(at.y));
            assert_eq!(found.expect(says).2, ink, "{says}");
        }
    }

    #[test]
    fn only_a_sorted_column_and_the_one_under_the_pointer_have_an_arrow() {
        let sorting = |sorted: Option<Sorted>, hot: bool| {
            let ctx = painter();
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let p = ui.painter().with_clip_rect(Rect::EVERYTHING);
                paint_sort(&p, &carbon::WHITE, ROOM, sorted.as_ref(), hot);
            });
            let lines = output.shapes.iter().filter(|s| {
                matches!(s.shape, Shape::LineSegment { .. })
                    && ROOM.contains_rect(s.shape.visual_bounding_rect())
            });
            let shafts = lines.count();
            output.drop_without_applying_deltas();
            shafts
        };
        assert_eq!(sorting(None, false), 0);
        assert_eq!(sorting(None, true), 2, "one up and one down");
        assert_eq!(sorting(Some(Sorted { by: Key::Label, down: false }), false), 1);
        assert_eq!(sorting(Some(Sorted { by: Key::Label, down: true }), true), 1);
    }
}
