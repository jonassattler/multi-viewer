//! Tables of KPIs out of the window: in pictures, in the look they have on the page, and as text.
//! In a picture there is all of a table, however much of it was scrolled out of sight.

use std::sync::Arc;

use egui::{Color32, Painter, Pos2, Rect, Vec2};
use plotcore::Figure;

use super::charts::{self, Chart};
use super::paint::{self, Frame, Hot, Widths};
use super::table::{whole, Shown, State, Table, View};
use crate::analysis::layout::Page;
use crate::carbon::{self, Tokens};
use crate::i18n::{Decimal, Sheet};
use crate::layout::ItemId;
use crate::names::Name;
use crate::tr;
use crate::units::shown;

/// What everything is relative to, over a table.
const RELATIVE_H: f32 = 24.0;
/// Between a chart and its legend.
const LEGEND: f32 = 12.0;

/// A table as it was shown when a picture of it was asked for.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub item: ItemId,
    pub name: Name,
    pub table: Arc<Table>,
    pub view: View,
    /// How wide its labels and columns are by what is in them.
    pub widths: Widths,
    /// The colours of its KPIs, on light and on dark.
    pub colours: Vec<[Color32; 2]>,
    /// How large it is on the screen.
    pub seen: Vec2,
}

/// What of a chart is in a picture.
#[derive(Clone, Copy, Debug)]
pub struct With {
    pub legend: bool,
    pub grid: bool,
}

impl Drawn {
    pub fn is_chart(&self) -> bool {
        self.view.shown != Shown::Table
    }

    fn chart(&self) -> Chart {
        Chart::of(&self.table, &self.view, |i| self.colours[i])
    }

    fn head(&self) -> f32 {
        if self.table.relative_to.is_some() {
            RELATIVE_H
        } else {
            0.0
        }
    }

    /// How large it is as it is on the screen, but whole.
    pub fn as_shown(&self) -> Vec2 {
        let head = Vec2::new(0.0, self.head());
        let size = match self.is_chart() {
            true => self.seen,
            false => {
                let wide = self.widths.in_room(self.seen.x.max(self.widths.all())).all();
                Vec2::new(wide, paint::height(self.table.rows.len()))
            }
        };
        self.needs(size + head)
    }

    /// `room`, or as much more as all of it needs.
    pub fn needs(&self, room: Vec2) -> Vec2 {
        let head = Vec2::new(0.0, self.head());
        let needs = match self.is_chart() {
            true => self.chart().needs(room - head),
            false => Vec2::new(self.widths.all(), paint::height(self.table.rows.len())),
        };
        room.max(needs + head)
    }

    /// Paint all of it in `room`, which is as large as it needs.
    pub fn paint(&self, p: &Painter, t: &Tokens, ruler: &Figure, room: Rect, with: With) {
        let ctx = p.ctx();
        if let Some(to) = &self.table.relative_to {
            let font = carbon::sans(carbon::BODY);
            let says = Name::plain(format!("{} ", tr!("kpi-relative-to"))).and(to);
            let job = says.fitted(ctx, &font, room.width()).job(&font, t.post_kpi);
            let galley = ctx.fonts_mut(|f| f.layout_job(job));
            p.galley(room.min, galley, t.post_kpi);
        }
        let room = room.with_min_y(room.top() + self.head());
        if !self.is_chart() {
            let high = paint::height(self.table.rows.len()).min(room.height());
            let at = room.with_max_y(room.top() + high);
            let frame = Frame { at, scroll: Vec2::ZERO, widths: self.widths.filling(room.width()) };
            let hot = Hot { picture: true, ..Hot::default() };
            paint::paint(p, t, &self.table, self.view.sorted.as_ref(), &frame, hot);
            return;
        }
        let mut chart = self.chart();
        chart.grid = with.grid;
        let mut over = room;
        if with.legend {
            let legend = chart.legend(ctx, room.width());
            let left = room.left() - charts::KEY_LEFT;
            let at = Pos2::new(left, room.bottom() - legend.size.y);
            over.max.y = at.y - LEGEND;
            charts::paint(p, t, &chart, &legend, at, None);
        }
        let laid = chart.lay(ctx, ruler, over.size());
        charts::paint(p, t, &chart, &laid, over.min, None);
    }
}

/// Where the tables of a page are in `room`: as on the page, or in all of it if there is one alone.
pub(crate) fn cells<'a>(
    tables: &'a [Drawn],
    page: Option<&Page>,
    room: Rect,
) -> Vec<(&'a Drawn, Rect)> {
    let (Some(page), [_, _, ..]) = (page, tables) else {
        return tables.iter().map(|table| (table, room)).collect();
    };
    let (cells, _) = page.lay(room);
    let of = |table: &'a Drawn| {
        let (_, rect) = cells.iter().find(|(id, _)| *id == table.item)?;
        // What is beside it on the page is not to touch it.
        Some((table, rect.shrink(GAP / 2.0)))
    };
    tables.iter().filter_map(of).collect()
}

/// Between two tables of a page.
const GAP: f32 = 12.0;

/// How large `room` has to be for each of the tables to have all it needs where it is.
pub(crate) fn needs(tables: &[Drawn], page: Option<&Page>, room: Vec2) -> Vec2 {
    let whole = Rect::from_min_size(Pos2::ZERO, room);
    let more = cells(tables, page, whole).into_iter().map(|(table, cell)| {
        let has = cell.size().max(Vec2::splat(1.0));
        table.needs(has) / has
    });
    room * more.fold(Vec2::splat(1.0), Vec2::max)
}

// --- as text ---------------------------------------------------------------------------------------

/// The names of the columns with their units, and under them the rows with where each is from: all of
/// that, whatever the labels leave out. Values are as they are shown, but to the last digit. Where
/// those of a column are in different units, these are in a column of their own after it, for the
/// values to stay numbers.
fn lines(table: &Table, sheet: Sheet) -> Vec<Vec<String>> {
    let columns = table.columns.iter().flat_map(|c| {
        let units = c.unit.is_none().then(|| tr!("kpi-unit-column", name = &c.name));
        std::iter::once(c.label()).chain(units)
    });
    let head = std::iter::once(tr!("kpi-path").to_owned()).chain(columns).collect();
    let line = |(r, row): (usize, &super::table::Row)| {
        let cells = row.cells.iter().enumerate().flat_map(|(c, cell)| {
            let value = match cell {
                None => String::new(),
                Some(v) if v.is_nan() => "NaN".to_owned(),
                Some(v) if sheet.decimal() == Decimal::Comma => v.to_string().replace('.', ","),
                Some(v) => v.to_string(),
            };
            let unit = table.columns[c].unit.is_none().then(|| shown(table.unit_beside(r, c)));
            std::iter::once(value).chain(unit)
        });
        std::iter::once(whole(&row.path).to_string()).chain(cells).collect()
    };
    let there = |(_, row): &(usize, &super::table::Row)| {
        !matches!(row.state, State::Failed(_)) || row.there
    };
    let rows = table.rows.iter().enumerate().filter(there).map(line);
    std::iter::once(head).chain(rows).collect()
}

/// As a spreadsheet takes it from the clipboard.
pub fn tabbed(table: &Table, sheet: Sheet) -> String {
    let clean = |cell: String| cell.replace(['\t', '\n', '\r'], " ");
    let line = |cells: Vec<String>| cells.into_iter().map(clean).collect::<Vec<_>>().join("\t");
    lines(table, sheet).into_iter().map(|cells| line(cells) + "\n").collect()
}

/// As a CSV file.
pub fn csv(table: &Table, sheet: Sheet) -> String {
    let between = sheet.between();
    let quoted = |cell: String| match cell.contains([between, '"', '\n', '\r']) {
        true => format!("\"{}\"", cell.replace('"', "\"\"")),
        false => cell,
    };
    let line = |cells: Vec<String>| {
        cells.into_iter().map(quoted).collect::<Vec<_>>().join(between.encode_utf8(&mut [0; 4]))
    };
    lines(table, sheet).into_iter().map(|cells| line(cells) + "\n").collect()
}

#[cfg(test)]
mod tests {
    use super::super::table::{Given, Role};
    use super::*;
    use crate::post::Kpi;
    use tsmodel::Unit;

    #[test]
    fn a_table_as_text_has_all_there_is() {
        let kpi = |name: &str, value: Option<f64>, unit: &str| Kpi {
            name: name.into(),
            value,
            unit: Unit::from_raw(unit),
        };
        let row = |id, run: &str, kpis: &[Kpi], state| Given {
            id,
            path: vec![(Role::Group(0), Name::plain(run)), (Role::Script, Name::plain("Run"))],
            kpis: (!kpis.is_empty()).then(|| kpis.into()),
            state,
            colours: [Color32::WHITE; 2],
            ai: false,
        };
        let first = [kpi("Speed", Some(1.0 / 3.0), "km/h"), kpi("a, \"b\"", None, "")];
        let given = vec![
            row(1, "run 1", &first, State::Ready),
            row(2, "run, 2", &first[..1], State::Ready),
            row(3, "run 3", &[], State::Failed("why".to_owned())),
        ];
        let table = Table::of(given, &View::default(), |unit| (unit.clone(), 1.0), false);
        assert_eq!(
            tabbed(&table, Sheet::Point),
            "Path\tSpeed [km/h]\ta, \"b\"\n\
             run 1 › Run\t0.3333333333333333\t\n\
             run, 2 › Run\t0.3333333333333333\t\n"
        );
        assert_eq!(
            csv(&table, Sheet::Point),
            "Path,Speed [km/h],\"a, \"\"b\"\"\"\n\
             run 1 › Run,0.3333333333333333,\n\
             \"run, 2 › Run\",0.3333333333333333,\n"
        );
        // As a spreadsheet in German reads it.
        assert!(tabbed(&table, Sheet::Comma).contains("run 1 › Run\t0,3333333333333333\t\n"));
        assert_eq!(
            csv(&table, Sheet::Comma),
            "Path;Speed [km/h];\"a, \"\"b\"\"\"\n\
             run 1 › Run;0,3333333333333333;\n\
             run, 2 › Run;0,3333333333333333;\n"
        );
        // Values in different units stay numbers.
        let bar = [kpi("Speed", Some(2.0), "bar")];
        let given = vec![row(1, "a", &first[..1], State::Ready), row(2, "b", &bar, State::Ready)];
        let table = Table::of(given, &View::default(), |unit| (unit.clone(), 1.0), false);
        assert_eq!(
            csv(&table, Sheet::Point),
            "Path,Speed,Speed (Unit)\na › Run,0.3333333333333333,km/h\nb › Run,2,bar\n"
        );
    }
}
