//! The KPIs of a table as bars or as donuts, in the look of Carbon Charts. What is drawn is worked
//! out first, then where it is, and is only then painted: the window and a picture do the same.
//!
//! By row the KPIs of each are together, every KPI in a colour of its own; by KPI those of all rows
//! are, in the colours of the rows. What is in another unit has a panel of its own, as it shares
//! neither an axis nor a sum with the others. What is empty or no number is left out.

use egui::emath::GuiRounding;
use egui::{
    Align2, Color32, Context, CornerRadius, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2,
};
use plotcore::{Axis, Figure};
use tsmodel::Unit;

use super::paint::label_job;
use super::table::{value, written, By, Mark, Shown, Table, View};
use crate::carbon::{self, Tokens};
use crate::names::Name;
use crate::text;
use crate::tr;
use crate::units::shown;

/// Bars are no thinner and no thicker than that, and so far apart: Carbon Charts' `maxWidth` and the
/// padding of its groups.
const BAR: [f32; 2] = [6.0, 16.0];
const BETWEEN: f32 = 5.0;
/// Between two groups of bars, and what the name of one needs.
const GROUPS: f32 = 16.0;
const NAMED: f32 = 56.0;
/// What is over the bars of a panel, below them, and between them and the numbers beside them.
const TITLE: f32 = 28.0;
const FOOT: f32 = 24.0;
const TICK: f32 = 8.0;
/// Between two panels, and how low the bars of one can be.
const PANELS: Vec2 = Vec2::new(24.0, 16.0);
const LEAST: f32 = 120.0;
/// Donuts are no smaller and no larger than that. Beside one is what each part is of all.
const DONUT: [f32; 2] = [112.0, 280.0];
const SHARES: Vec2 = Vec2::new(48.0, 20.0);
/// The ring of a donut is a quarter of its radius, and that much is between two parts, by the radius
/// and at the least.
const RING: f32 = 0.25;
const GAP: [f32; 2] = [0.0125, 1.5];
/// How much further out the part under the pointer goes.
const OUT: f32 = 3.0;
/// How large the figures in a donut are: no larger than the first, and by its radius the second.
const FIGURE: [f32; 2] = [24.0, 0.24];
const FIGURE_UNIT: [f32; 2] = [15.0, 0.15];
/// The legend: its rows, the box of the colour in one and what is around that, what is between two
/// items, and how long a name can be.
const KEY_H: f32 = 26.0;
const KEY: f32 = 13.0;
const KEY_GAP: f32 = 4.0;
const KEYS: f32 = 10.0;
const KEY_NAME: f32 = 260.0;
/// How wide the line is around the colour that is pointed at, and what is left free for it before the
/// first of them: that is at the edge of what is seen. A part of a pixel more, as it is put on those.
const KEY_LINE: f32 = 2.0;
pub const KEY_LEFT: f32 = KEY_LINE + 1.0;
/// What is said over a chart that its names leave out.
const COMMON: f32 = 24.0;
/// How large what can be pointed at is at least.
const HIT: f32 = 24.0;

// --- what is drawn ---------------------------------------------------------------------------------

/// What has a colour: a KPI or a row.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: Name,
    /// On light and on dark.
    pub colours: [Color32; 2],
    pub of: Mark,
}

/// A value that is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bit {
    pub part: usize,
    pub row: usize,
    pub column: usize,
    pub value: f64,
}

/// Values that are together: the bars beside one another, or a donut.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: Name,
    pub of: Mark,
    pub bits: Vec<Bit>,
}

/// What is in one unit.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub unit: Unit,
    /// The parts it has any of: each has its place in every group, whether it is there or not.
    pub parts: Vec<usize>,
    pub groups: Vec<Group>,
    /// What everything is relative to, where that is a value on its axis.
    pub reference: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub donuts: bool,
    pub grid: bool,
    /// What the names of the rows leave out, said over it.
    pub common: Name,
    pub parts: Vec<Part>,
    pub panels: Vec<Panel>,
}

impl Chart {
    /// The values of a table; `palette` are the colours of the first, the second… KPI.
    pub fn of(table: &Table, view: &View, palette: impl Fn(usize) -> [Color32; 2]) -> Chart {
        let of_row = |row: usize| Mark { row: Some(row), column: None };
        let of_column = |column: usize| Mark { row: None, column: Some(column) };
        let parts: Vec<Part> = match view.by {
            By::Row => {
                let all = table.columns.iter().enumerate();
                all.map(|(c, column)| Part {
                    name: Name::plain(column.name.as_str()),
                    colours: palette(c),
                    of: of_column(c),
                })
                .collect()
            }
            By::Kpi => {
                let all = table.rows.iter().enumerate();
                all.map(|(r, row)| Part {
                    name: written(&row.label),
                    colours: row.colours,
                    of: of_row(r),
                })
                .collect()
            }
        };
        // A column can have more than one: what is in each is in a panel of its own.
        let mut units: Vec<&Unit> = Vec::new();
        for (c, row) in
            (0..table.columns.len()).flat_map(|c| table.rows.iter().map(move |r| (c, r)))
        {
            let there = units.iter().any(|unit| unit.label() == row.units[c].label());
            if row.cells[c].is_some_and(f64::is_finite) && !there {
                units.push(&row.units[c]);
            }
        }
        let bit = |unit: &Unit, row: usize, column: usize| {
            let of = &table.rows[row];
            let is = of.units[column].label() == unit.label();
            let value = of.cells[column].filter(|v| v.is_finite() && is)?;
            let part = if view.by == By::Row { column } else { row };
            Some(Bit { part, row, column, value })
        };
        let rows = 0..table.rows.len();
        let columns = 0..table.columns.len();
        let panels = units.into_iter().map(|unit| {
            let groups: Vec<Group> = match view.by {
                By::Row => rows
                    .clone()
                    .map(|r| Group {
                        name: written(&table.rows[r].label),
                        of: of_row(r),
                        bits: columns.clone().filter_map(|c| bit(unit, r, c)).collect(),
                    })
                    .collect(),
                By::Kpi => columns
                    .clone()
                    .map(|c| Group {
                        name: Name::plain(table.columns[c].name.as_str()),
                        of: of_column(c),
                        bits: rows.clone().filter_map(|r| bit(unit, r, c)).collect(),
                    })
                    .collect(),
            };
            let groups: Vec<Group> = groups.into_iter().filter(|g| !g.bits.is_empty()).collect();
            let there = |part: &usize| groups.iter().flat_map(|g| &g.bits).any(|b| b.part == *part);
            let reference = match unit.label() {
                "" => Some(1.0),
                "%" => Some(100.0),
                _ => None,
            };
            Panel {
                unit: unit.clone(),
                parts: (0..parts.len()).filter(there).collect(),
                reference: reference.filter(|_| table.mark.is_some()),
                groups,
            }
        });
        let panels: Vec<Panel> = panels.filter(|p| !p.groups.is_empty()).collect();
        let common = written(&table.corner);
        Chart { donuts: view.shown == Shown::Donuts, grid: true, common, parts, panels }
    }

    /// Those parts there is anything of: what is in the legend.
    fn used(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.parts.len()).filter(|part| self.panels.iter().any(|p| p.parts.contains(part)))
    }

    /// Which KPIs a panel is of, where that has to be said: there is more than one, and their names
    /// are not below the bars.
    fn title(&self, panel: &Panel) -> Name {
        let unit = match panel.unit.label() {
            "" => String::new(),
            unit => format!("[{}]", shown(unit)),
        };
        let columns = panel.parts.iter().map(|&part| &self.parts[part]);
        let columns = columns.filter(|part| part.of.column.is_some());
        let names: Vec<Name> = columns.map(|part| part.name.clone()).collect();
        match self.panels.len() > 1 && !names.is_empty() {
            true if unit.is_empty() => Name::list(&names, 3),
            true => Name::list(&names, 3).with(&format!(" {unit}")),
            false => Name::plain(unit),
        }
    }
}

// --- where it is -----------------------------------------------------------------------------------

/// Where a value is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Bar(Rect),
    /// A part of a ring: the radius of its middle, how thick it is, from which angle to which,
    /// clockwise from the top, and how wide what is between it and the next is.
    Arc {
        centre: Pos2,
        radius: f32,
        width: f32,
        angles: [f32; 2],
        gap: f32,
    },
}

fn on_ring(centre: Pos2, radius: f32, angle: f32) -> Pos2 {
    centre + Vec2::new(angle.sin(), -angle.cos()) * radius
}

impl Place {
    fn contains(&self, p: Pos2) -> bool {
        match *self {
            Place::Bar(rect) => {
                let more = Vec2::new(BETWEEN / 2.0, ((HIT - rect.height()) / 2.0).max(0.0));
                rect.expand2(more).contains(p)
            }
            Place::Arc { centre, radius, width, angles, .. } => {
                let to = p - centre;
                let angle = to.x.atan2(-to.y).rem_euclid(std::f32::consts::TAU);
                let near = (to.length() - radius).abs() <= width.max(HIT) / 2.0;
                near && (angles[0]..=angles[1]).contains(&angle)
            }
        }
    }

    /// A place on it, to point at.
    pub fn middle(&self) -> Pos2 {
        match *self {
            Place::Bar(rect) => rect.center(),
            Place::Arc { centre, radius, angles, .. } => {
                on_ring(centre, radius, (angles[0] + angles[1]) / 2.0)
            }
        }
    }

    fn bounds(&self) -> Rect {
        match *self {
            Place::Bar(rect) => rect,
            Place::Arc { centre, radius, width, .. } => {
                Rect::from_center_size(centre, Vec2::splat(2.0 * radius + width))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Grid,
    /// The lines the numbers and the names are beside.
    Axis,
    Zero,
    /// Where what everything is relative to is.
    Reference,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ink {
    Primary,
    Secondary,
}

/// Something that is written, and the row or the column whose name it is.
#[derive(Clone, Debug)]
pub struct Text {
    pub rect: Rect,
    pub name: Name,
    /// What it is where there is room for all of it.
    pub whole: Name,
    pub of: Option<Mark>,
    font: FontId,
    ink: Ink,
}

/// All of a chart, or of its legend, from its left top on.
#[derive(Clone, Debug, Default)]
pub struct Laid {
    pub size: Vec2,
    pub bits: Vec<(Place, Bit)>,
    pub rules: Vec<(Rule, [Pos2; 2])>,
    pub texts: Vec<Text>,
    /// The colours in a legend, by the parts they are of, and all of the room of each: as many as
    /// it has texts, and in their order.
    pub keys: Vec<(usize, Rect, Rect)>,
    /// What a donut has in the place of its parts: the middle of a ring, and its radius.
    pub none: Vec<(Pos2, f32)>,
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Over {
    Bit(Bit),
    /// What a text or a colour of the legend is of.
    Of(Mark),
}

impl Laid {
    pub fn over(&self, p: Pos2) -> Option<Over> {
        if let Some((_, bit)) = self.bits.iter().find(|(place, _)| place.contains(p)) {
            return Some(Over::Bit(*bit));
        }
        // In a legend the colour is what is meant as much as its name.
        if let Some(i) = self.keys.iter().position(|(_, _, whole)| whole.contains(p)) {
            return Some(Over::Of(self.texts.get(i)?.of?));
        }
        let text = self.texts.iter().find(|text| text.of.is_some() && text.rect.contains(p));
        Some(Over::Of(text?.of?))
    }

    fn write(
        &mut self,
        ctx: &Context,
        name: &Name,
        (size, heavy): (f32, bool),
        ink: Ink,
        (at, align): (Pos2, Align2),
        room: f32,
    ) -> Rect {
        // As Carbon Charts has it: titles in Plex Sans, all else in the condensed one.
        let font = if heavy { carbon::semibold(size) } else { carbon::condensed(size) };
        let fitted = name.fitted(ctx, &font, room);
        let job = fitted.job(&font, Color32::WHITE);
        let wide = ctx.fonts_mut(|f| f.layout_job(job).size());
        let rect = align.anchor_size(at, wide);
        self.texts.push(Text { rect, name: fitted, whole: name.clone(), of: None, font, ink });
        rect
    }

    /// Leave some room over all there is.
    fn move_down(&mut self, by: f32) {
        let by = Vec2::new(0.0, by);
        for (place, _) in &mut self.bits {
            match place {
                Place::Bar(rect) => *rect = rect.translate(by),
                Place::Arc { centre, .. } => *centre += by,
            }
        }
        self.rules.iter_mut().flat_map(|(_, ends)| ends).for_each(|p| *p += by);
        self.none.iter_mut().for_each(|(centre, _)| *centre += by);
        self.texts.iter_mut().for_each(|text| text.rect = text.rect.translate(by));
        self.size += by;
    }

    /// Say that the last text is the name of something.
    fn is_of(&mut self, of: Mark) {
        if let Some(text) = self.texts.last_mut() {
            text.of = Some(of);
        }
    }
}

fn wide(ctx: &Context, text: &str, font: FontId) -> f32 {
    ctx.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x)
}

/// How many columns `n` equal parts of `room` are best put in, and how large each is then: as near
/// to `aspect` as they can be while they are as wide as `least`; taller than there is room for where
/// they would be too low.
fn in_grid(n: usize, room: Vec2, least: Vec2, aspect: f32) -> (usize, Vec2) {
    let cell = |columns: usize| {
        let rows = n.div_ceil(columns);
        let gaps = Vec2::new((columns - 1) as f32, (rows - 1) as f32) * PANELS;
        (room - gaps) / Vec2::new(columns as f32, rows as f32)
    };
    let fits = (1..=n.max(1)).filter(|&columns| cell(columns).x >= least.x);
    let off = |columns: usize| {
        let size = cell(columns).max(least);
        (size.x / size.y / aspect).ln().abs()
    };
    let columns = fits.min_by(|&a, &b| off(a).total_cmp(&off(b))).unwrap_or(1);
    (columns, cell(columns).max(least).floor())
}

/// How wide the bars of a group are together, one of them `bar`.
fn group_wide(panel: &Panel, bar: f32) -> f32 {
    let parts = panel.parts.len() as f32;
    parts * bar + (parts - 1.0) * BETWEEN
}

/// Beside a donut there is what its parts are of all, and over it its name.
fn around_donut() -> Vec2 {
    2.0 * SHARES + Vec2::new(0.0, TITLE)
}

fn donuts_in(n: usize, room: Vec2) -> (usize, Vec2) {
    let least = around_donut() + Vec2::splat(DONUT[0]);
    in_grid(n, room, least, least.x / least.y)
}

/// What the values of a panel are numbered at, and what these run from and to: past the last value
/// where that is between two of them, and never without the zero that every bar begins at.
fn scale(ruler: &Figure, panel: &Panel, height: f32) -> (Vec<(f64, String)>, [f64; 2]) {
    let values = panel.groups.iter().flat_map(|g| &g.bits).map(|b| b.value);
    let [mut lo, mut hi] =
        values.chain(panel.reference).fold([0.0_f64; 2], |[lo, hi], v| [lo.min(v), hi.max(v)]);
    if lo == hi {
        hi = 1.0;
    }
    let ticks = |lo: f64, hi: f64| {
        ruler.ticks_between(Axis::Y, lo, hi, f64::from(height)).unwrap_or_default()
    };
    let first = ticks(lo, hi);
    if let [(a, _), (b, _), ..] = &first[..] {
        let step = b - a;
        let air = step * 1e-6;
        let last = first[first.len() - 1].0;
        if hi > last + air {
            hi = last + step;
        }
        if lo < a - air {
            lo = a - step;
        }
    }
    (ticks(lo, hi), [lo, hi])
}

/// How wide a scroll bar is, and what is beside it.
pub const SCROLL: f32 = 12.0;

impl Chart {
    /// Lay it out in `room` where it can be scrolled: beside the bar that is needed for it.
    pub fn lay_scrolled(&self, ctx: &Context, ruler: &Figure, room: Vec2) -> Laid {
        let laid = self.lay(ctx, ruler, room);
        let more = laid.size.x > room.x || laid.size.y > room.y;
        let bar = |over: f32| if over > 0.0 { SCROLL } else { 0.0 };
        let beside = room - Vec2::new(bar(laid.size.y - room.y), bar(laid.size.x - room.x));
        if more {
            self.lay(ctx, ruler, beside)
        } else {
            laid
        }
    }

    /// Lay it out in `room`: larger than that where what is in it needs more.
    pub fn lay(&self, ctx: &Context, ruler: &Figure, room: Vec2) -> Laid {
        let head = self.head();
        let below = room - Vec2::new(0.0, head);
        let mut out = match self.donuts {
            true => self.lay_donuts(ctx, below),
            false => self.lay_bars(ctx, ruler, below),
        };
        if head > 0.0 {
            out.move_down(head);
            let at = (Pos2::ZERO, Align2::LEFT_TOP);
            out.write(ctx, &self.common, (carbon::LABEL, false), Ink::Secondary, at, room.x);
        }
        out
    }

    fn head(&self) -> f32 {
        if self.common.text().is_empty() {
            0.0
        } else {
            COMMON
        }
    }

    /// About how large it is at the least in `room` with its legend, without anything to measure
    /// its texts with.
    pub fn needs(&self, room: Vec2) -> Vec2 {
        const LETTER: f32 = 7.0;
        const SIDE: f32 = 64.0;
        let keys = self.used().map(|part| {
            let name = self.parts[part].name.text().chars().count() as f32 * LETTER;
            name.min(KEY_NAME) + KEY + KEY_GAP + KEYS
        });
        let rows = (keys.sum::<f32>() / (room.x * 0.8).max(KEY_NAME)).ceil();
        let around = Vec2::new(0.0, self.head() + rows * KEY_H + 12.0);
        let room = room - around;
        let n = match self.donuts {
            true => self.panels.iter().map(|p| p.groups.len()).sum(),
            false => self.panels.len(),
        };
        let (columns, size) = match self.donuts {
            true => donuts_in(n, room),
            false => self.bars_in(SIDE, room),
        };
        let columns = columns.min(n.max(1));
        let cells = Vec2::new(columns as f32, n.div_ceil(columns) as f32);
        cells * size + (cells - Vec2::splat(1.0)).max(Vec2::ZERO) * PANELS + around
    }

    /// In how many columns its panels are, with the numbers beside each `side` wide, and how large
    /// one is.
    fn bars_in(&self, side: f32, room: Vec2) -> (usize, Vec2) {
        let need = |panel: &Panel| {
            let one = (group_wide(panel, BAR[0]) + GROUPS).max(NAMED);
            side + panel.groups.len() as f32 * one
        };
        let least = self.panels.iter().map(need).fold(0.0, f32::max);
        in_grid(self.panels.len(), room, Vec2::new(least, LEAST + TITLE + FOOT), 1.8)
    }

    fn lay_bars(&self, ctx: &Context, ruler: &Figure, room: Vec2) -> Laid {
        let mut out = Laid::default();
        let n = self.panels.len();
        if n == 0 {
            return out;
        }
        let small = carbon::condensed(carbon::LABEL);
        // The numbers beside each are as many as there is room for: about as wide as here.
        let sides = self.panels.iter().map(|panel| {
            let (ticks, _) = scale(ruler, panel, room.y / n as f32);
            ticks.iter().map(|(_, text)| wide(ctx, text, small.clone())).fold(0.0, f32::max) + TICK
        });
        let side = sides.fold(0.0, f32::max).ceil();
        let (columns, size) = self.bars_in(side, room);

        for (i, panel) in self.panels.iter().enumerate() {
            let at = Vec2::new((i % columns) as f32, (i / columns) as f32) * (size + PANELS);
            let cell = Rect::from_min_size(at.to_pos2(), size);
            out.size = out.size.max(cell.max.to_vec2());
            let plot = Rect::from_min_max(
                cell.min + Vec2::new(side, TITLE),
                cell.max - Vec2::new(0.0, FOOT),
            );
            let title = self.title(panel);
            let top = (Pos2::new(cell.left(), cell.top()), Align2::LEFT_TOP);
            out.write(ctx, &title, (carbon::LABEL, true), Ink::Primary, top, cell.width());
            for end in [plot.left_top(), plot.right_bottom()] {
                out.rules.push((Rule::Axis, [plot.left_bottom(), end]));
            }

            let (ticks, [lo, hi]) = scale(ruler, panel, plot.height());
            let y = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
            for (v, text) in &ticks {
                let at = y(*v);
                let is_zero = v.abs() < (hi - lo) * 1e-9;
                let rule = if is_zero { Rule::Zero } else { Rule::Grid };
                out.rules.push((rule, [Pos2::new(plot.left(), at), Pos2::new(plot.right(), at)]));
                let beside = (Pos2::new(plot.left() - TICK, at), Align2::RIGHT_CENTER);
                let text = Name::plain(text.clone());
                out.write(ctx, &text, (carbon::LABEL, false), Ink::Secondary, beside, side);
            }
            let slot = plot.width() / panel.groups.len() as f32;
            let parts = panel.parts.len() as f32;
            let bar = ((slot * 0.7 - (parts - 1.0) * BETWEEN) / parts).clamp(BAR[0], BAR[1]);
            let bar = bar.floor();
            for (g, group_of) in panel.groups.iter().enumerate() {
                let middle = plot.left() + (g as f32 + 0.5) * slot;
                let left = (middle - group_wide(panel, bar) / 2.0).round();
                for bit in &group_of.bits {
                    let place = panel.parts.iter().position(|part| *part == bit.part);
                    let x = left + place.unwrap_or_default() as f32 * (bar + BETWEEN);
                    let ends = [Pos2::new(x, y(0.0)), Pos2::new(x + bar, y(bit.value))];
                    out.bits.push((Place::Bar(Rect::from_points(&ends)), *bit));
                }
                let below = (Pos2::new(middle, plot.bottom() + TICK), Align2::CENTER_TOP);
                let name = &group_of.name;
                out.write(ctx, name, (carbon::LABEL, false), Ink::Secondary, below, slot - 8.0);
                out.is_of(group_of.of);
            }
            if let Some(v) = panel.reference {
                let at = y(v);
                let line = [Pos2::new(plot.left(), at), Pos2::new(plot.right(), at)];
                out.rules.push((Rule::Reference, line));
            }
        }
        out
    }

    fn lay_donuts(&self, ctx: &Context, room: Vec2) -> Laid {
        let mut out = Laid::default();
        let all = self.panels.iter().flat_map(|p| p.groups.iter().map(move |g| (p, g)));
        let all: Vec<(&Panel, &Group)> = all.collect();
        if all.is_empty() {
            return out;
        }
        let (columns, size) = donuts_in(all.len(), room);
        let around = around_donut();
        for (i, (panel, group)) in all.into_iter().enumerate() {
            let at = Vec2::new((i % columns) as f32, (i / columns) as f32) * (size + PANELS);
            let cell = Rect::from_min_size(at.to_pos2(), size);
            out.size = out.size.max(cell.max.to_vec2());
            let across = (size - around).min_elem().clamp(DONUT[0], DONUT[1]);
            let centre = Pos2::new(cell.center().x, cell.center().y + TITLE / 2.0);
            let width = (across / 2.0 * RING).round();
            let radius = (across - width) / 2.0;

            let over = centre.y - across / 2.0 - SHARES.y - TITLE / 2.0;
            let top = (Pos2::new(centre.x, over), Align2::CENTER_CENTER);
            out.write(ctx, &group.name, (carbon::BODY, true), Ink::Primary, top, size.x);
            out.is_of(group.of);

            let total: f64 = group.bits.iter().map(|b| b.value).sum();
            let inside = 2.0 * radius - width - 12.0;
            let say = |out: &mut Laid, large: &str, below: &str| {
                let by = |[most, part]: [f32; 2]| most.min(part * across / 2.0).round();
                let under = by(FIGURE_UNIT).max(carbon::LABEL);
                let up = if below.is_empty() { 0.0 } else { under / 2.0 + 1.0 };
                let at = (centre - Vec2::new(0.0, up), Align2::CENTER_CENTER);
                // Smaller where there is not enough room: a number is not to be cut.
                let mut size = by(FIGURE).max(carbon::LABEL);
                while size > carbon::LABEL && wide(ctx, large, carbon::condensed(size)) > inside {
                    size -= 1.0;
                }
                let (large, below) = (Name::plain(large), Name::plain(below));
                out.write(ctx, &large, (size, false), Ink::Secondary, at, f32::INFINITY);
                let at = (centre + Vec2::new(0.0, size / 2.0 + 2.0), Align2::CENTER_CENTER);
                out.write(ctx, &below, (under, false), Ink::Secondary, at, inside);
            };
            // Parts of a sum are not what is below zero, and of nothing there are none.
            if group.bits.iter().any(|b| b.value < 0.0) || total <= 0.0 {
                let why = if total == 0.0 { tr!("kpi-all-zero") } else { tr!("kpi-negative") };
                say(&mut out, tr!("kpi-not-drawn"), why);
                out.none.push((centre, across / 2.0));
                continue;
            }
            say(&mut out, &value(total), shown(panel.unit.label()).as_ref());
            let turn = std::f32::consts::TAU;
            let parts = group.bits.iter().filter(|b| b.value > 0.0).count();
            let mut from = 0.0;
            let mut last: Option<Rect> = None;
            for bit in group.bits.iter().filter(|b| b.value > 0.0) {
                let share = (bit.value / total) as f32;
                let to = from + share * turn;
                let gap = match parts {
                    1 => 0.0,
                    // One that is hardly there is still seen.
                    _ => (GAP[0] * across / 2.0).max(GAP[1]).min((to - from) * radius * 0.6),
                };
                let angles = [from, to];
                out.bits.push((Place::Arc { centre, radius, width, angles, gap }, *bit));
                let middle = (from + to) / 2.0;
                from = to;
                let at = on_ring(centre, across / 2.0 + 7.0, middle);
                let side = Vec2::new(middle.sin(), -middle.cos());
                let says = percent(f64::from(share));
                let size = Vec2::new(wide(ctx, &says, carbon::condensed(carbon::LABEL)), 14.0);
                let at = at + side * size / 2.0;
                let rect = Rect::from_center_size(at, size).expand(1.0);
                if share < 0.02 || last.is_some_and(|last| last.intersects(rect)) {
                    continue;
                }
                last = Some(rect);
                let at = (at, Align2::CENTER_CENTER);
                out.write(
                    ctx,
                    &Name::plain(says),
                    (carbon::LABEL, false),
                    Ink::Secondary,
                    at,
                    f32::INFINITY,
                );
            }
        }
        out
    }

    /// Which colour is what, in as many rows as that needs.
    pub fn legend(&self, ctx: &Context, room: f32) -> Laid {
        let mut out = Laid::default();
        let mut at = Pos2::new(KEY_LEFT, 0.0);
        for part in self.used() {
            let name = &self.parts[part].name;
            let before = out.texts.len();
            let left = KEY + KEY_GAP;
            let most = KEY_NAME.min(room - KEY_LEFT - left);
            let place = (at + Vec2::new(left, KEY_H / 2.0), Align2::LEFT_CENTER);
            let style = (carbon::LABEL, false);
            let text = out.write(ctx, name, style, Ink::Secondary, place, most);
            if text.right() > room && at.x > KEY_LEFT {
                out.texts.truncate(before);
                at = Pos2::new(KEY_LEFT, at.y + KEY_H);
                let place = (at + Vec2::new(left, KEY_H / 2.0), Align2::LEFT_CENTER);
                out.write(ctx, name, style, Ink::Secondary, place, most);
            }
            let text = out.texts.last_mut().expect("it was just written");
            let right = text.rect.right() + KEYS / 2.0;
            let whole = Rect::from_min_max(at, Pos2::new(right, at.y + KEY_H));
            let key =
                Rect::from_min_size(at + Vec2::new(0.0, (KEY_H - KEY) / 2.0), Vec2::splat(KEY));
            text.of = Some(self.parts[part].of);
            out.keys.push((part, key, whole));
            out.size = out.size.max(whole.max.to_vec2());
            at.x = whole.right() + KEYS / 2.0;
        }
        out
    }
}

/// A part of one as it is written beside a donut.
pub fn percent(share: f64) -> String {
    format!("{}%", text::number((share * 1000.0).round() / 10.0))
}

// --- painting --------------------------------------------------------------------------------------

/// How a colour steps back while another one is pointed at, as Carbon Charts has it.
const FAINT: f32 = 0.3;

/// A colour under the pointer: as Carbon Charts has it, 7% darker of all there is of light.
fn under_pointer(colour: Color32) -> Color32 {
    let rgb = [colour.r(), colour.g(), colour.b()].map(|c| f32::from(c) / 255.0);
    let (least, most) = (rgb[0].min(rgb[1]).min(rgb[2]), rgb[0].max(rgb[1]).max(rgb[2]));
    let light = (least + most) / 2.0;
    let darker = (light - 0.07).max(0.0);
    // The hue and the saturation stay: how far each is from the middle goes with how far it can.
    let reach = |light: f32| 1.0 - (2.0 * light - 1.0).abs();
    let by = if reach(light) > 0.0 { reach(darker) / reach(light) } else { 0.0 };
    let [r, g, b] = rgb.map(|c| ((darker + (c - light) * by) * 255.0).round() as u8);
    Color32::from_rgb(r, g, b)
}

/// A part of a ring as a thick line along its middle. What is between it and the next is as wide at
/// the inside as at the outside: both are cut along the radius between them, and not each along its
/// own, which would leave a wedge.
fn arc(centre: Pos2, radius: f32, width: f32, angles: [f32; 2], gap: f32) -> (Vec<Pos2>, bool) {
    let [from, to] = angles;
    let steps = ((to - from) / 0.05).ceil().max(1.0) as usize;
    let at = |i: usize| on_ring(centre, radius, from + (to - from) * i as f32 / steps as f32);
    if to - from >= std::f32::consts::TAU - 1e-4 {
        return ((0..steps).map(at).collect(), true);
    }
    // A line is cut square to the way it goes: right at its ends, square to that radius.
    let long = (to - from) * radius - gap;
    let straight = (long / 3.0).min(0.02 * width).max(0.0);
    let on = |angle: f32, by: f32| {
        on_ring(centre, radius, angle) + Vec2::new(angle.cos(), angle.sin()) * by
    };
    let half = gap / 2.0;
    let near = (half + straight) / radius;
    let between = |i: &usize| {
        let angle = (to - from) * *i as f32 / steps as f32;
        angle > near && to - from - angle > near
    };
    let mut points = vec![on(from, half), on(from, half + straight)];
    points.extend((1..steps).filter(between).map(at));
    points.extend([on(to, -half - straight), on(to, -half)]);
    (points, false)
}

/// Paint what was laid out, its left top at `at`. `hot` is what is pointed at: a value, or a part of
/// the legend. Either way the others step back from all that is in its colour.
pub fn paint(p: &Painter, t: &Tokens, chart: &Chart, laid: &Laid, at: Pos2, hot: Option<Over>) {
    let by = at.to_vec2();
    let sight = p.clip_rect();
    let ppp = p.ctx().pixels_per_point();
    let theme = usize::from(t.dark);
    let marked = hot.map(|over| match over {
        Over::Bit(bit) => chart.parts[bit.part].of,
        Over::Of(mark) => mark,
    });
    // Not see-through: the grid is under them.
    let faint = |colour: Color32| t.background.lerp_to_gamma(colour, FAINT);
    let lines = |of: fn(Rule) -> bool| {
        for (rule, [a, b]) in laid.rules.iter().filter(|(rule, _)| of(*rule)) {
            let (a, b) = (*a + by, *b + by);
            let y = a.y.round_to_pixel_center(ppp);
            let across = a.x..=b.x;
            match rule {
                Rule::Grid => _ = p.hline(across, y, Stroke::new(1.0, t.layer_accent_01)),
                Rule::Axis if a.x == b.x => {
                    let x = a.x.round_to_pixel_center(ppp);
                    p.vline(x, b.y..=a.y, Stroke::new(1.0, t.border_strong_01));
                }
                Rule::Axis | Rule::Zero => {
                    p.hline(across, y, Stroke::new(1.0, t.border_strong_01));
                }
                // Carbon's threshold, in the colour that marks the same in a table.
                Rule::Reference => {
                    let ends = [Pos2::new(a.x, y), Pos2::new(b.x, y)];
                    p.extend(Shape::dashed_line(&ends, Stroke::new(1.0, t.post_kpi), 4.0, 4.0));
                }
            }
        }
    };
    if chart.grid {
        lines(|rule| rule == Rule::Grid);
    }
    for (place, bit) in &laid.bits {
        if !place.bounds().translate(by).intersects(sight) {
            continue;
        }
        let full = chart.parts[bit.part].colours[theme];
        let is_hot = hot == Some(Over::Bit(*bit));
        let colour = match marked {
            _ if is_hot => under_pointer(full),
            Some(mark) if !mark.covers(bit.row, bit.column) => faint(full),
            _ => full,
        };
        match *place {
            Place::Bar(rect) => {
                _ = p.rect_filled(rect.translate(by), CornerRadius::ZERO, colour);
            }
            Place::Arc { centre, radius, width, angles, gap } => {
                let out = if is_hot { OUT } else { 0.0 };
                let (radius, width) = (radius + out / 2.0, width + out);
                let stroke = Stroke::new(width, colour);
                p.add(match arc(centre + by, radius, width, angles, gap) {
                    (points, true) => Shape::closed_line(points, stroke),
                    (points, false) => Shape::line(points, stroke),
                });
            }
        }
    }
    for (centre, radius) in &laid.none {
        p.circle_stroke(*centre + by, *radius, Stroke::new(1.0, t.border_subtle_01));
    }
    lines(|rule| rule != Rule::Grid);
    for (part, key, _) in &laid.keys {
        let part = &chart.parts[*part];
        let colour = match marked {
            Some(mark) if mark != part.of && same_kind(mark, part.of) => faint(part.colours[theme]),
            _ => part.colours[theme],
        };
        // A box with a line of the ground around the colour, and the focus around that.
        let key = key.translate(by).round_to_pixels(ppp);
        if marked == Some(part.of) {
            p.rect_filled(key.expand(KEY_LINE), CornerRadius::same(3), t.interactive);
            p.rect_filled(key, CornerRadius::same(2), t.background);
        }
        p.rect_filled(key.shrink(1.0), CornerRadius::same(1), colour);
    }
    for text in &laid.texts {
        let rect = text.rect.translate(by);
        if !rect.intersects(sight) {
            continue;
        }
        let ink = match text.ink {
            Ink::Primary => t.text_primary,
            Ink::Secondary => t.text_secondary,
        };
        let is_hot = text.of.is_some() && marked == text.of;
        let inks = if is_hot { [t.text_primary; 2] } else { [ink, t.text_helper] };
        let job = label_job(p.ctx(), &text.name, &text.font, f32::INFINITY, inks);
        let galley = p.ctx().fonts_mut(|f| f.layout_job(job));
        p.galley(rect.min, galley, ink);
    }
}

/// Whether both are rows, or both columns.
fn same_kind(a: Mark, b: Mark) -> bool {
    a.row.is_some() == b.row.is_some()
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::table::{Given, Path, Reference, Role};
    use super::*;
    use crate::post::Kpi;

    /// A row by its name: the name of each KPI, its value and its unit.
    pub type Said<'a> = (&'a str, &'a [(&'a str, f64, &'a str)]);

    pub fn table(rows: &[Said], view: &View) -> Table {
        let given = rows.iter().enumerate().map(|(i, (run, kpis))| {
            let kpis = kpis.iter().map(|(name, value, unit)| Kpi {
                name: (*name).into(),
                value: (!value.is_nan()).then_some(*value),
                unit: Unit::from_raw(unit),
            });
            let path: Path =
                vec![(Role::Group(0), Name::plain(*run)), (Role::Script, Name::plain("Zones"))];
            Given {
                id: i as u32 + 1,
                path,
                kpis: Some(kpis.collect()),
                state: super::super::table::State::Ready,
                colours: [Color32::from_gray(i as u8), Color32::from_gray(100 + i as u8)],
                ai: false,
            }
        });
        Table::of(given.collect(), view, |unit| (unit.clone(), 1.0), false)
    }

    pub const RUNS: [Said<'static>; 3] = [
        ("one", &[("easy", 30.0, "min"), ("hard", 10.0, "min"), ("speed", 12.0, "km/h")]),
        ("two", &[("easy", 45.0, "min"), ("hard", f64::NAN, ""), ("speed", 14.0, "km/h")]),
        ("three", &[("easy", 5.0, "min"), ("hard", 5.0, "min"), ("speed", 0.0, "km/h")]),
    ];

    fn view(shown: Shown, by: By) -> View {
        View { shown, by, ..View::default() }
    }

    fn chart(view: &View) -> Chart {
        Chart::of(&table(&RUNS, view), view, |i| [Color32::from_rgb(i as u8, 1, 1); 2])
    }

    pub fn painter() -> Context {
        let ctx = Context::default();
        ctx.set_fonts(carbon::fonts());
        ctx.run_ui(egui::RawInput::default(), |_| {}).drop_without_applying_deltas();
        ctx
    }

    /// The bars of a chart, by what they are of.
    fn bars(laid: &Laid) -> Vec<(usize, usize, Rect)> {
        let bar = |(place, bit): &(Place, Bit)| match place {
            Place::Bar(rect) => Some((bit.row, bit.column, *rect)),
            Place::Arc { .. } => None,
        };
        laid.bits.iter().filter_map(bar).collect()
    }

    #[test]
    fn what_is_in_one_unit_is_together() {
        let by_row = chart(&view(Shown::Bars, By::Row));
        let sizes: Vec<Vec<usize>> =
            by_row.panels.iter().map(|p| p.groups.iter().map(|g| g.bits.len()).collect()).collect();
        assert_eq!(sizes, [vec![2, 1, 2], vec![1, 1, 1]], "what is empty is left out");
        assert_eq!(by_row.title(&by_row.panels[0]).text(), "easy, hard [min]");
        assert_eq!(by_row.common.text(), "… › Zones");
        // Each KPI has the colour of its place in the table.
        let colours: Vec<u8> = by_row.parts.iter().map(|p| p.colours[0].r()).collect();
        assert_eq!(colours, [0, 1, 2]);

        let by_kpi = chart(&view(Shown::Bars, By::Kpi));
        let names: Vec<&str> =
            by_kpi.panels.iter().flat_map(|p| &p.groups).map(|g| g.name.text()).collect();
        assert_eq!(names, ["easy", "hard", "speed"]);
        assert_eq!(by_kpi.title(&by_kpi.panels[1]).text(), "[km/h]");
        assert_eq!(by_kpi.parts[2].colours, [Color32::from_gray(2), Color32::from_gray(102)]);

        // One KPI in two units that do not convert is in both panels.
        let rows: [Said; 2] = [("a", &[("Mean", 1.0, "bar")]), ("b", &[("Mean", 2.0, "km/h")])];
        for by in By::ALL {
            let view = view(Shown::Bars, by);
            let two = Chart::of(&table(&rows, &view), &view, |_| [Color32::WHITE; 2]);
            let units: Vec<&str> = two.panels.iter().map(|p| p.unit.label()).collect();
            assert_eq!(units, ["bar", "km/h"], "{by:?}");
            assert!(two.panels.iter().all(|p| p.groups.len() == 1 && p.groups[0].bits.len() == 1));
        }

        // Relative to a row there are no units any more, and all of it is on one axis.
        let relative = Some(Reference::Row(1));
        let one = chart(&View { relative, ..view(Shown::Bars, By::Row) });
        assert_eq!((one.panels.len(), one.panels[0].reference), (1, Some(1.0)));
    }

    #[test]
    fn bars_begin_at_zero_and_are_as_long_as_they_are_large() {
        let (ctx, ruler) = (painter(), crate::figure::base_figure());
        let chart = chart(&view(Shown::Bars, By::Row));
        let room = Vec2::new(900.0, 600.0);
        let laid = chart.lay(&ctx, &ruler, room);
        assert!(laid.size.x <= room.x && laid.size.y <= room.y, "{:?}", laid.size);
        let all = bars(&laid);
        let bar = |r, c| all.iter().find(|(row, column, _)| (*row, *column) == (r, c)).unwrap().2;
        assert_eq!(bar(0, 0).bottom(), bar(0, 1).bottom());
        assert!((bar(0, 0).height() / bar(0, 1).height() - 3.0).abs() < 0.01);
        // One that is missing leaves its place free.
        let apart = |r: usize| bar(r, 1).left() - bar(r, 0).left();
        assert_eq!(apart(0), apart(2));
        assert!(bar(1, 0).width() <= BAR[1] && bar(1, 0).width() >= BAR[0]);
        assert_eq!(bar(0, 1).left() - bar(0, 0).right(), BETWEEN);
        // Each panel has its two axes, and what it is in over it as Carbon's title of one.
        let axes = laid.rules.iter().filter(|(rule, _)| *rule == Rule::Axis).count();
        assert_eq!(axes, 2 * chart.panels.len());
        let title = laid.texts.iter().find(|text| text.whole.text() == "easy, hard [min]");
        assert_eq!(title.expect("a title").ink, Ink::Primary);
        for text in &laid.texts {
            let font = match text.ink {
                Ink::Primary => carbon::semibold(carbon::LABEL),
                Ink::Secondary => carbon::condensed(carbon::LABEL),
            };
            assert_eq!(text.font, font, "{}", text.whole.text());
        }
        // All of them are where they are found, one of nothing too.
        for (place, bit) in &laid.bits {
            assert_eq!(laid.over(place.middle()), Some(Over::Bit(*bit)));
        }
        // With no room for them it is as wide as they need.
        let narrow = chart.lay(&ctx, &ruler, Vec2::new(60.0, 60.0));
        assert!(narrow.size.x > 60.0 && narrow.size.y > 2.0 * LEAST);
        let needs = chart.needs(Vec2::new(60.0, 60.0));
        assert!(needs.x >= narrow.size.x && needs.y >= narrow.size.y, "{needs} {:?}", narrow.size);
    }

    #[test]
    fn values_below_zero_are_below_the_line() {
        let (ctx, ruler) = (painter(), crate::figure::base_figure());
        let rows: [Said; 1] = [("a", &[("x", -2.0, ""), ("y", 1.0, "")])];
        let of = |shown| {
            let view = view(shown, By::Row);
            let chart = Chart::of(&table(&rows, &view), &view, |_| [Color32::WHITE; 2]);
            chart.lay(&ctx, &ruler, Vec2::new(500.0, 400.0))
        };
        let laid = of(Shown::Bars);
        let all = bars(&laid);
        assert_eq!(all[0].2.top(), all[1].2.bottom());
        let zero = laid.rules.iter().find(|(rule, _)| *rule == Rule::Zero).expect("a line at it");
        assert_eq!(zero.1[0].y, all[0].2.top());
        // They are no part of a sum, which is said where the donut would be.
        let laid = of(Shown::Donuts);
        assert!(laid.bits.is_empty() && laid.none.len() == 1);
        assert!(laid.texts.iter().any(|text| text.whole.text() == "negative values"));
    }

    #[test]
    fn a_donut_has_the_share_of_each() {
        let (ctx, ruler) = (painter(), crate::figure::base_figure());
        let chart = chart(&view(Shown::Donuts, By::Row));
        let laid = chart.lay(&ctx, &ruler, Vec2::new(900.0, 700.0));
        let angles = |r: usize, c: usize| {
            let bit = laid.bits.iter().find(|(_, bit)| (bit.row, bit.column) == (r, c));
            match bit.unwrap().0 {
                Place::Arc { angles, .. } => angles[1] - angles[0],
                Place::Bar(_) => panic!("no part of a donut"),
            }
        };
        let turn = std::f32::consts::TAU;
        assert!((angles(0, 0) / turn - 0.75).abs() < 0.02);
        assert!((angles(1, 0) - turn).abs() < 1e-4, "one alone is all of it");
        for (place, _) in &laid.bits {
            let Place::Arc { radius, width, .. } = place else { panic!("no part of a donut") };
            // The radius is that of the middle of the ring.
            let outside = radius + width / 2.0;
            assert!((width / outside - RING).abs() < 0.01, "{width} of {outside}");
        }
        let says: Vec<&str> = laid.texts.iter().map(|text| text.whole.text()).collect();
        assert!(says.contains(&"40") && says.contains(&"75%") && says.contains(&"25%"), "{says:?}");
        assert!(says.contains(&"all are zero"), "{says:?}");
        for (place, bit) in &laid.bits {
            assert_eq!(laid.over(place.middle()), Some(Over::Bit(*bit)));
        }
    }

    #[test]
    fn what_is_under_the_pointer_is_a_little_darker_and_of_the_same_hue() {
        // Carbon's purple-70, 7% darker, as Sass has it.
        let near = |a: Color32, b: [u8; 3]| {
            let by = [a.r(), a.g(), a.b()].into_iter().zip(b).map(|(a, b)| a.abs_diff(b));
            by.max().unwrap() <= 1
        };
        let hot = under_pointer(Color32::from_rgb(0x69, 0x29, 0xc4));
        assert!(near(hot, [0x59, 0x23, 0xa7]), "{hot:?}");
        assert_eq!(under_pointer(Color32::BLACK), Color32::BLACK);
        let gray = under_pointer(Color32::from_gray(0x80));
        assert!(gray.r() == gray.g() && gray.g() == gray.b() && gray.r() < 0x80, "{gray:?}");
    }

    #[test]
    fn a_legend_goes_on_below_and_leaves_out_what_is_not_there() {
        let ctx = painter();
        let rows: [Said; 1] =
            [("a", &[("one", 1.0, ""), ("two", f64::NAN, ""), ("three", 3.0, "")])];
        let view = view(Shown::Bars, By::Row);
        let chart = Chart::of(&table(&rows, &view), &view, |_| [Color32::WHITE; 2]);
        let legend = chart.legend(&ctx, 500.0);
        let names: Vec<&str> = legend.texts.iter().map(|text| text.whole.text()).collect();
        assert_eq!((names, legend.size.y), (vec!["one", "three"], KEY_H));
        assert_eq!(chart.legend(&ctx, 60.0).size.y, 2.0 * KEY_H);
        // The line around a colour that is pointed at is inside of it, too.
        for room in [500.0, 60.0] {
            let legend = chart.legend(&ctx, room);
            let whole = Rect::from_min_size(Pos2::ZERO, legend.size);
            assert!(legend
                .keys
                .iter()
                .all(|(_, key, _)| whole.contains_rect(key.expand(KEY_LINE))));
        }
        let of = Mark { row: None, column: Some(2) };
        assert_eq!(legend.over(legend.texts[1].rect.center()), Some(Over::Of(of)));
        assert_eq!(legend.over(legend.keys[1].1.center()), Some(Over::Of(of)), "its colour");
    }

    /// The colours that were painted, by how much of each there is: of bars and of parts of a ring.
    fn painted(chart: &Chart, laid: &Laid, hot: Option<Over>) -> Vec<Color32> {
        let ctx = painter();
        let out = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint(ui.painter(), carbon::tokens(false), chart, laid, Pos2::ZERO, hot);
        });
        let colour = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
            Shape::Rect(r) => Some(r.fill),
            Shape::Path(p) => match &p.stroke.color {
                egui::epaint::ColorMode::Solid(c) => Some(*c),
                egui::epaint::ColorMode::UV(_) => None,
            },
            _ => None,
        };
        let all = out.shapes.iter().filter_map(colour).collect();
        out.drop_without_applying_deltas();
        all
    }

    #[test]
    fn a_colour_stands_out_by_any_of_what_is_in_it() {
        let (ctx, ruler) = (painter(), crate::figure::base_figure());
        for shown in [Shown::Bars, Shown::Donuts] {
            let view = view(shown, By::Row);
            let inks = [0x20, 0x60, 0xa0].map(Color32::from_gray);
            let chart = Chart::of(&table(&RUNS, &view), &view, |i| [inks[i]; 2]);
            let laid = chart.lay(&ctx, &ruler, Vec2::new(900.0, 700.0));
            let legend = chart.legend(&ctx, 900.0);
            let count = |all: &[Color32], ink: Color32| all.iter().filter(|c| **c == ink).count();
            let plain = painted(&chart, &laid, None);
            let of = |part| laid.bits.iter().filter(|(_, bit)| bit.part == part).count();
            assert_eq!([0, 1, 2].map(|i| count(&plain, inks[i])), [0, 1, 2].map(of));
            // By its bar or its part of a ring, that one is darker and the others in it stay; by its
            // colour in the legend all of them do.
            let bit = laid.bits.iter().find(|(_, bit)| bit.part == 0).unwrap().1;
            let by_key = legend.over(legend.keys[0].1.center());
            for (hot, darker) in [(Some(Over::Bit(bit)), 1), (by_key, 0)] {
                let all = painted(&chart, &laid, hot);
                assert_eq!([0, 1, 2].map(|i| count(&all, inks[i])), [of(0) - darker, 0, 0]);
                assert_eq!(count(&all, under_pointer(inks[0])), darker);
                // And so it does in the legend.
                let keys = painted(&chart, &legend, hot);
                assert_eq!([0, 1, 2].map(|i| count(&keys, inks[i])), [1, 0, 0]);
            }
        }
    }

    #[test]
    fn parts_of_a_ring_are_as_far_apart_inside_as_outside() {
        let centre = Pos2::new(300.0, 200.0);
        let (radius, width, gap) = (70.0, 20.0, 2.0);
        // The two corners at the end of a part and those at the beginning of the next one, as a
        // line is cut: square to its last piece.
        let ends = |angles: [f32; 2]| {
            let (points, whole) = arc(centre, radius, width, angles, gap);
            assert!(!whole);
            let cut = |at: Pos2, next: Pos2| {
                let across = (next - at).normalized().rot90() * width / 2.0;
                let mut corners = [at + across, at - across];
                corners.sort_by(|a, b| a.distance(centre).total_cmp(&b.distance(centre)));
                corners
            };
            let n = points.len();
            [cut(points[0], points[1]), cut(points[n - 1], points[n - 2])]
        };
        for middle in [0.3, 1.7, 3.0, 5.1] {
            for long in [0.05, 0.4, 2.0] {
                let ([_, a], [b, _]) =
                    (ends([middle - long, middle]), ends([middle, middle + long]));
                let [inside, outside] = [0, 1].map(|i| a[i].distance(b[i]));
                assert!((inside - gap).abs() < 0.1, "{inside} at {middle}, {long}");
                assert!((outside - gap).abs() < 0.1, "{outside} at {middle}, {long}");
            }
        }
    }
}
