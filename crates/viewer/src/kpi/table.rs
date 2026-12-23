//! What is in a table of KPIs, apart from how it is drawn: which results go into one table, what its
//! columns and the labels of its rows are, and its values as they are, or relative to one of them, to
//! a column or to a row.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use egui::Color32;
use tsmodel::Unit;

use crate::files::FileId;
use crate::names::{Name, WITHIN};
use crate::post::Kpi;
use crate::text;
use crate::units::{factor_between, in_brackets, quotient};

// --- how a table is shown --------------------------------------------------------------------------

/// What a table is drawn as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shown {
    #[default]
    Table,
    Bars,
    Donuts,
}

impl Shown {
    pub const ALL: [Shown; 3] = [Shown::Table, Shown::Bars, Shown::Donuts];

    pub fn label(self) -> &'static str {
        match self {
            Shown::Table => "Table",
            Shown::Bars => "Bar Chart",
            Shown::Donuts => "Donut Chart",
        }
    }
}

/// What the bars beside one another are of, and what a donut is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum By {
    /// All KPIs of a row, each in a colour of its own.
    #[default]
    Row,
    /// A KPI of every row, in the colours of those.
    Kpi,
}

impl By {
    pub const ALL: [By; 2] = [By::Row, By::Kpi];

    pub fn label(self) -> &'static str {
        match self {
            By::Row => "By Row",
            By::Kpi => "By KPI",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            By::Row => "The KPIs of a row together, each KPI in a color of its own",
            By::Kpi => "A KPI of all rows together, in the colors of their time series",
        }
    }
}

/// What the values are divided by: rows by their result, columns by the name of the KPI.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Reference {
    /// All of them by one.
    Value(FileId, String),
    /// Those of each row by the one it has there.
    Column(String),
    /// Those of each column by the one there.
    Row(FileId),
}

/// What rows are sorted by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Label,
    Column(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sorted {
    pub by: Key,
    /// The largest first.
    pub down: bool,
}

/// How a table is shown.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct View {
    pub shown: Shown,
    pub by: By,
    /// Leave out of the labels what all of them say.
    pub hide: bool,
    pub relative: Option<Reference>,
    /// None, and the rows are in the order they were added in.
    pub sorted: Option<Sorted>,
}

impl Default for View {
    fn default() -> View {
        let (shown, by) = (Shown::default(), By::default());
        View { shown, by, hide: true, relative: None, sorted: None }
    }
}

impl View {
    /// Sort by `key`: up, then down, then not any more.
    pub fn sort(&mut self, key: Key) {
        self.sorted = match self.sorted.take() {
            Some(now) if now.by == key && now.down => None,
            Some(now) if now.by == key => Some(Sorted { by: key, down: true }),
            _ => Some(Sorted { by: key, down: false }),
        };
    }
}

// --- which go together -----------------------------------------------------------------------------

/// The columns of some results: every KPI any of them has, in the order they are first seen in, each
/// in the unit of the first that has a value.
pub fn columns<'a>(all: impl IntoIterator<Item = &'a [Kpi]>) -> Vec<Kpi> {
    let mut out: Vec<Kpi> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for kpi in all.into_iter().flatten() {
        match at.get(kpi.name.as_str()) {
            None => {
                at.insert(&kpi.name, out.len());
                out.push(kpi.clone());
            }
            Some(&i) if out[i].value.is_none() && kpi.value.is_some() => out[i] = kpi.clone(),
            Some(_) => {}
        }
    }
    out
}

/// Whether two sets of KPIs go into one table: they have the same names, or one has some of the
/// other's and none besides; and what both have is in units that convert. What has no value is in
/// any unit.
pub fn fits(a: &[Kpi], b: &[Kpi]) -> bool {
    let (few, many) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let there: HashMap<&str, &Kpi> = many.iter().map(|k| (k.name.as_str(), k)).collect();
    few.iter().all(|k| {
        let converts = |other: &&Kpi| {
            let empty = k.value.is_none() || other.value.is_none();
            empty || factor_between(&k.unit, &other.unit).is_some()
        };
        there.get(k.name.as_str()).is_some_and(converts)
    })
}

// --- labels ----------------------------------------------------------------------------------------

/// What a part of a path is. Two parts of the same kind are compared with one another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    File,
    /// A group, by how many are around it.
    Group(usize),
    Series,
    /// What a script made that the KPIs are of, by how many were made before it.
    Made(usize),
    Script,
}

/// A path: from the file, or the outermost group, to the script.
pub type Path = Vec<(Role, Name)>;

/// A part of a label, or that something was left out there.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Text(Name),
    Cut,
}

/// What stands for what was left out.
pub const CUT: &str = "…";

/// A whole path as it is written.
pub fn whole(path: &Path) -> Name {
    Name::joined(path.iter().map(|(_, name)| name), WITHIN)
}

/// A label as it is written, without how its parts differ.
pub fn written(label: &[Piece]) -> Name {
    let cut = Name::plain(CUT);
    let parts = label.iter().map(|piece| match piece {
        Piece::Text(name) => name,
        Piece::Cut => &cut,
    });
    Name::joined(parts, WITHIN)
}

/// What of a label tells it from the others: all but the signs that something was left out.
fn told(label: &[Piece]) -> Name {
    let parts = label.iter().filter_map(|piece| match piece {
        Piece::Text(name) => Some(name),
        Piece::Cut => None,
    });
    Name::joined(parts, WITHIN)
}

/// `path` with only the parts that `keep` says, and where some between them, before or after them were
/// left out, a sign of that.
fn cut(path: &Path, keep: impl Fn(Role) -> bool) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for (role, name) in path {
        if keep(*role) {
            out.push(Piece::Text(name.clone()));
        } else if out.last() != Some(&Piece::Cut) {
            out.push(Piece::Cut);
        }
    }
    out
}

/// What each row is called, and what is over those labels. With `hide`, what is the same in all of
/// them is left out of them, and said over them instead.
pub fn labels(paths: &[&Path], hide: bool) -> (Vec<Vec<Piece>>, Vec<Piece>) {
    let as_is = || paths.iter().map(|path| cut(path, |_| true)).collect();
    let Some((first, rest)) = paths.split_first().filter(|(_, rest)| hide && !rest.is_empty())
    else {
        return (as_is(), Vec::new());
    };
    let everywhere = |(role, name): &&(Role, Name)| {
        rest.iter().all(|path| path.iter().any(|(r, n)| r == role && n.text() == name.text()))
    };
    let mut common: Vec<Role> = first.iter().filter(everywhere).map(|(role, _)| *role).collect();
    // Each is called something: rows that are the same in everything are called after the script.
    if paths.iter().any(|path| path.iter().all(|(role, _)| common.contains(role))) {
        common.retain(|role| *role != Role::Script);
    }
    if common.is_empty() {
        return (as_is(), Vec::new());
    }
    let short = paths.iter().map(|path| cut(path, |role| !common.contains(&role))).collect();
    (short, cut(first, |role| common.contains(&role)))
}

/// Two texts in the order a reader has them in: `run 2` before `run 10`.
fn in_order(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (n, m) = (digits(a), digits(b));
        let order = if n > 0 && m > 0 {
            let number = |s: &str| s.trim_start_matches('0').to_owned();
            let (x, y) = (number(&a[..n]), number(&b[..m]));
            (a, b) = (&a[n..], &b[m..]);
            x.len().cmp(&y.len()).then_with(|| x.cmp(&y))
        } else {
            let (x, y) = (a.chars().next(), b.chars().next());
            let (Some(x), Some(y)) = (x, y) else { return x.is_some().cmp(&y.is_some()) };
            (a, b) = (&a[x.len_utf8()..], &b[y.len_utf8()..]);
            x.to_lowercase().cmp(y.to_lowercase())
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

// --- a table ---------------------------------------------------------------------------------------

/// How far a result is.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Ready,
    /// It is being made, or waits for its turn.
    Waits,
    Failed(String),
}

/// A result that is to be a row.
#[derive(Clone, Debug)]
pub struct Given {
    pub id: FileId,
    pub path: Path,
    pub kpis: Option<Arc<[Kpi]>>,
    pub state: State,
    /// Its colour, on a light ground and on a dark one.
    pub colours: [Color32; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub name: String,
    /// The unit its values are shown in.
    pub unit: Unit,
}

impl Column {
    /// What is over its values: its name, and its unit in brackets.
    pub fn label(&self) -> String {
        format!("{}{}", self.name, in_brackets(self.unit.label()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: FileId,
    pub label: Vec<Piece>,
    pub path: Path,
    /// A value for each column: None where it is empty, and NaN where it cannot be said.
    pub cells: Vec<Option<f64>>,
    pub state: State,
    pub colours: [Color32; 2],
    /// Whether there is a result, though all of it may be empty.
    pub there: bool,
}

/// Which of a table everything is relative to, by the places of its row and its column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub row: Option<usize>,
    pub column: Option<usize>,
}

impl Mark {
    /// Whether it is this value, or a row or a column this one is in.
    pub fn covers(self, row: usize, column: usize) -> bool {
        self.row.is_none_or(|r| r == row) && self.column.is_none_or(|c| c == column)
    }
}

/// A table as it is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// What is over the labels of the rows: what these do not say, as all of them would.
    pub corner: Vec<Piece>,
    /// What all is relative to, and what that is called.
    pub mark: Option<Mark>,
    pub relative_to: Option<Name>,
}

/// The unit of a value that is relative to another one in the same.
fn one(percent: bool) -> (Unit, f64) {
    match percent {
        true => (Unit::from_raw("%"), 100.0),
        false => (Unit::none(), 1.0),
    }
}

impl Table {
    /// A table of these rows. `unit` says in which unit values are to be shown that are in another,
    /// and what they are multiplied by for that; with `percent` relative values are percentages.
    pub fn of(
        given: Vec<Given>,
        view: &View,
        unit: impl Fn(&Unit) -> (Unit, f64),
        percent: bool,
    ) -> Table {
        let there = columns(given.iter().filter_map(|row| row.kpis.as_deref()));
        let at: HashMap<&str, usize> =
            there.iter().enumerate().map(|(i, k)| (k.name.as_str(), i)).collect();
        let (columns, by): (Vec<Column>, Vec<f64>) = there
            .iter()
            .map(|k| {
                let (unit, by) = unit(&k.unit);
                (Column { name: k.name.clone(), unit }, by)
            })
            .unzip();
        let paths: Vec<&Path> = given.iter().map(|row| &row.path).collect();
        let (labels, corner) = labels(&paths, view.hide);
        let rows = given.iter().zip(labels).map(|(row, label)| {
            let mut cells = vec![None; there.len()];
            for kpi in row.kpis.iter().flat_map(|all| all.iter()) {
                let i = at[kpi.name.as_str()];
                let into = factor_between(&kpi.unit, &there[i].unit);
                // One whose unit does not convert is moved to another table before it is drawn.
                cells[i] = kpi.value.map(|v| into.map_or(f64::NAN, |into| v * into * by[i]));
            }
            Row {
                id: row.id,
                label,
                path: row.path.clone(),
                cells,
                state: row.state.clone(),
                colours: row.colours,
                there: row.kpis.is_some(),
            }
        });
        let rows = rows.collect();
        let mut table = Table { columns, rows, corner, mark: None, relative_to: None };
        if let Some(to) = &view.relative {
            table.relate(to, percent);
        }
        if let Some(sorted) = &view.sorted {
            table.sort(sorted);
        }
        table
    }

    fn column(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.name == name)
    }

    pub fn row(&self, id: FileId) -> Option<usize> {
        self.rows.iter().position(|r| r.id == id)
    }

    /// Divide every value by the one `to` says. What there is no such value for, or a zero, is NaN;
    /// what is empty stays that. Nothing is done where the reference is gone.
    fn relate(&mut self, to: &Reference, percent: bool) {
        let mark = match to {
            Reference::Value(row, column) => {
                self.row(*row).zip(self.column(column)).map(|(r, c)| (Some(r), Some(c)))
            }
            Reference::Column(column) => self.column(column).map(|c| (None, Some(c))),
            Reference::Row(row) => self.row(*row).map(|r| (Some(r), None)),
        };
        let Some((row, column)) = mark else { return };
        self.relative_to = Some(self.called(row, column));
        self.mark = Some(Mark { row, column });
        // The unit of the values in each column, and what they are multiplied by for it. A value
        // over one in the same unit has none.
        let units: Vec<(Unit, f64)> = self
            .columns
            .iter()
            .map(|c| {
                let by = column.map_or(&c.unit, |column| &self.columns[column].unit);
                match factor_between(&c.unit, by) {
                    Some(into) => {
                        let (unit, times) = one(percent);
                        (unit, into * times)
                    }
                    None => (quotient(&c.unit, by), 1.0),
                }
            })
            .collect();
        let before: Vec<Vec<Option<f64>>> = self.rows.iter().map(|r| r.cells.clone()).collect();
        for (r, cells) in self.rows.iter_mut().enumerate() {
            for (c, cell) in cells.cells.iter_mut().enumerate() {
                let by = before[row.unwrap_or(r)][column.unwrap_or(c)];
                let by = by.filter(|v| *v != 0.0).unwrap_or(f64::NAN);
                *cell = cell.map(|v| v / by * units[c].1);
            }
        }
        for (column, (unit, _)) in self.columns.iter_mut().zip(units) {
            column.unit = unit;
        }
    }

    /// What a value, a column or a row is called where it is said what all is relative to.
    fn called(&self, row: Option<usize>, column: Option<usize>) -> Name {
        let row = row.map(|r| (r, told(&self.rows[r].label)));
        match (row, column) {
            (Some((r, row)), Some(c)) => {
                let value = self.rows[r].cells[c].map_or_else(|| "empty".to_owned(), value);
                let unit = in_brackets(self.columns[c].unit.label());
                Name::plain(format!("{} of ", self.columns[c].name))
                    .and(&row)
                    .with(&format!(": {value}{unit}"))
            }
            (Some((_, row)), None) => row,
            (None, Some(c)) => Name::plain(self.columns[c].name.clone()),
            (None, None) => Name::default(),
        }
    }

    /// Put the rows in order; those with nothing there are the last, whichever way.
    fn sort(&mut self, sorted: &Sorted) {
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        let turned = |o: Ordering| if sorted.down { o.reverse() } else { o };
        match &sorted.by {
            Key::Label => {
                let names: Vec<Name> = self.rows.iter().map(|r| written(&r.label)).collect();
                order.sort_by(|&a, &b| turned(in_order(names[a].text(), names[b].text())));
            }
            Key::Column(name) => {
                let Some(c) = self.column(name) else { return };
                let of = |r: usize| self.rows[r].cells[c].filter(|v| !v.is_nan());
                order.sort_by(|&a, &b| match (of(a), of(b)) {
                    (Some(a), Some(b)) => turned(a.total_cmp(&b)),
                    (a, b) => b.is_some().cmp(&a.is_some()),
                });
            }
        }
        if let Some(Mark { row: Some(row), .. }) = &mut self.mark {
            *row = order.iter().position(|r| r == row).unwrap_or_default();
        }
        let mut rows: Vec<Option<Row>> =
            std::mem::take(&mut self.rows).into_iter().map(Some).collect();
        self.rows = order.into_iter().filter_map(|r| rows[r].take()).collect();
    }
}

/// A value as it stands in a table.
pub fn value(v: f64) -> String {
    match v.is_nan() {
        true => "NaN".to_owned(),
        false => text::reading(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kpi(name: &str, value: impl Into<Option<f64>>, unit: &str) -> Kpi {
        Kpi { name: name.into(), value: value.into(), unit: Unit::from_raw(unit) }
    }

    fn row(id: FileId, path: &str, kpis: &[Kpi]) -> Given {
        let parts: Vec<&str> = path.split('/').collect();
        let last = parts.len() - 1;
        let role = |i: usize| match last - i {
            0 => Role::Script,
            1 => Role::Series,
            _ => Role::Group(i),
        };
        let path = parts.iter().enumerate().map(|(i, p)| (role(i), Name::from(*p))).collect();
        let colours = [Color32::BLACK, Color32::WHITE];
        Given { id, path, kpis: Some(kpis.into()), state: State::Ready, colours }
    }

    fn table(rows: &[Given], view: &View) -> Table {
        Table::of(rows.to_vec(), view, |unit| (unit.clone(), 1.0), false)
    }

    fn cells(t: &Table) -> Vec<Vec<Option<f64>>> {
        t.rows.iter().map(|r| r.cells.clone()).collect()
    }

    fn heads(t: &Table) -> Vec<String> {
        t.columns.iter().map(Column::label).collect()
    }

    /// Two runs: a rate, a speed, and one that only the second has.
    fn runs() -> Vec<Given> {
        let first = [kpi("Rate", 100.0, "/min"), kpi("Speed", 10.0, "km/h")];
        let second = [kpi("Rate", 150.0, "/min"), kpi("Speed", 5.0, "m/s"), kpi("Way", 3.0, "km")];
        vec![row(1, "run 1/watch/Run", &first), row(2, "run 2/watch/Run", &second)]
    }

    fn close(a: &[Option<f64>], b: &[Option<f64>]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|pair| match pair {
                (Some(a), Some(b)) => (a.is_nan() && b.is_nan()) || (a - b).abs() < 1e-9,
                (a, b) => a == b,
            })
    }

    #[test]
    fn those_with_the_same_kpis_or_some_of_them_go_together() {
        let [a, b, c] = ["a", "b", "c"].map(|name| kpi(name, 1.0, ""));
        let set = |of: &[&Kpi]| of.iter().map(|k| (*k).clone()).collect::<Vec<_>>();
        assert!(fits(&set(&[&a, &b]), &set(&[&b, &a])));
        assert!(fits(&set(&[&a, &b, &c]), &set(&[&b])) && fits(&set(&[&b]), &set(&[&a, &b, &c])));
        assert!(!fits(&set(&[&a, &b]), &set(&[&b, &c])), "each has one that the other has not");
        assert!(!fits(&set(&[&a]), &set(&[&b])));
        assert!(fits(&[], &set(&[&a])), "nothing is a part of everything");
    }

    #[test]
    fn a_column_has_one_unit_that_the_others_convert_to() {
        let speed = |unit: &str| [kpi("Speed", 36.0, unit)];
        assert!(fits(&speed("km/h"), &speed("m/s")));
        assert!(!fits(&speed("km/h"), &speed("bar")) && !fits(&speed("km/h"), &speed("")));
        assert!(fits(&speed("laps"), &speed("laps")), "nobody knows it, but it is the same");
        assert!(fits(&speed("km/h"), &[kpi("Speed", None, "")]), "nothing is in any unit");

        let t = table(&runs(), &View::default());
        assert_eq!(heads(&t), ["Rate [/min]", "Speed [km/h]", "Way [km]"]);
        assert!(close(&t.rows[0].cells, &[Some(100.0), Some(10.0), None]));
        assert!(close(&t.rows[1].cells, &[Some(150.0), Some(18.0), Some(3.0)]));
        // The first that has a value says the unit.
        let empty = row(3, "run 3/watch/Run", &[kpi("Speed", None, "")]);
        let rows: Vec<Given> = [empty].into_iter().chain(runs()).collect();
        assert_eq!(heads(&table(&rows, &View::default()))[0], "Speed [km/h]");
        // And the settings another one.
        let knots = |unit: &Unit| match unit.label() {
            "km/h" => (Unit::from_raw("m/s"), 1.0 / 3.6),
            _ => (unit.clone(), 1.0),
        };
        let t = Table::of(runs(), &View::default(), knots, false);
        assert_eq!(t.columns[1].label(), "Speed [m/s]");
        assert!(close(&[t.rows[0].cells[1], t.rows[1].cells[1]], &[Some(10.0 / 3.6), Some(5.0)]));
    }

    #[test]
    fn labels_leave_out_what_all_of_them_say() {
        let said = |rows: &[Given], hide: bool| {
            let t = table(rows, &View { hide, ..View::default() });
            let labels: Vec<String> =
                t.rows.iter().map(|r| written(&r.label).to_string()).collect();
            (labels, written(&t.corner).to_string())
        };
        let (labels, corner) = said(&runs(), true);
        assert_eq!((labels[0].as_str(), labels[1].as_str()), ("run 1 › …", "run 2 › …"));
        assert_eq!(corner, "… › watch › Run");
        let (labels, corner) = said(&runs(), false);
        assert_eq!((labels[0].as_str(), corner.as_str()), ("run 1 › watch › Run", ""));
        // One alone is called what it is.
        assert_eq!(said(&runs()[..1], true).0, ["run 1 › watch › Run"]);
        // In the middle, and where one has a group that the other has not.
        let rows = [row(1, "a/x/s/Run", &[]), row(2, "b/x/s/Run", &[]), row(3, "s/Run", &[])];
        assert_eq!(said(&rows[..2], true).0, ["a › …", "b › …"]);
        assert_eq!(said(&rows, true).0, ["a › x › … › Run", "b › x › … › Run", "… › Run"]);
        // Two that are the same in everything still have a name.
        let twice = [row(1, "a/s/Run", &[]), row(2, "a/s/Run", &[])];
        assert_eq!(said(&twice, true).0, ["… › Run", "… › Run"]);
    }

    #[test]
    fn values_are_relative_to_one_to_a_column_or_to_a_row() {
        let with = |to: Reference| View { relative: Some(to), ..View::default() };
        let rate = "Rate".to_owned();
        // To a row, each column by itself: there are no units left.
        let t = table(&runs(), &with(Reference::Row(1)));
        assert!(close(&t.rows[0].cells, &[Some(1.0), Some(1.0), None]));
        assert!(close(&t.rows[1].cells, &[Some(1.5), Some(1.8), Some(f64::NAN)]));
        assert_eq!(heads(&t), ["Rate", "Speed", "Way"]);
        assert_eq!(*t.relative_to.as_ref().unwrap(), "run 1");
        assert_eq!(t.mark, Some(Mark { row: Some(0), column: None }));
        // To a column, each row by itself: what is in another unit is in both of them.
        let t = table(&runs(), &with(Reference::Column(rate.clone())));
        assert!(close(&t.rows[1].cells, &[Some(1.0), Some(18.0 / 150.0), Some(3.0 / 150.0)]));
        assert_eq!(t.columns[0].label(), "Rate");
        assert!(t.columns[1].label().contains("km/h/"), "{}", t.columns[1].label());
        assert_eq!(*t.relative_to.as_ref().unwrap(), "Rate");
        // To a value, all of them.
        let t = table(&runs(), &with(Reference::Value(2, rate)));
        assert!(close(&t.rows[0].cells, &[Some(100.0 / 150.0), Some(10.0 / 150.0), None]));
        assert_eq!(*t.relative_to.as_ref().unwrap(), "Rate of run 2: 150 [/min]");
        let mark = t.mark.unwrap();
        assert!(mark.covers(1, 0) && !mark.covers(0, 0) && !mark.covers(1, 1));
        // As percentages, but for those that are none.
        let view = with(Reference::Column("Rate".into()));
        let t = Table::of(runs(), &view, |unit| (unit.clone(), 1.0), true);
        assert!(close(&t.rows[0].cells, &[Some(100.0), Some(0.1), None]));
        assert_eq!(t.columns[0].label(), "Rate [%]");
        // One that is gone is none.
        let t = table(&runs(), &with(Reference::Row(9)));
        assert!(t.mark.is_none() && t.relative_to.is_none() && t.rows[0].cells[0] == Some(100.0));
    }

    #[test]
    fn what_is_divided_by_nothing_is_no_number() {
        let rows = [
            row(1, "a/s/Run", &[kpi("x", 0.0, "m"), kpi("y", 2.0, "km")]),
            row(2, "b/s/Run", &[kpi("x", 5.0, "m"), kpi("y", None, "km")]),
        ];
        let with = |to: Reference| View { relative: Some(to), ..View::default() };
        let nan = Some(f64::NAN);
        let t = table(&rows, &with(Reference::Value(1, "x".into())));
        assert!(close(&t.rows[0].cells, &[nan, nan]) && close(&t.rows[1].cells, &[nan, None]));
        let t = table(&rows, &with(Reference::Value(2, "y".into())));
        assert!(close(&t.rows[0].cells, &[nan, nan]), "it is empty");
        let t = table(&rows, &with(Reference::Column("x".into())));
        assert!(close(&t.rows[0].cells, &[nan, nan]));
        assert!(close(&t.rows[1].cells, &[Some(1.0), None]), "only the row of the zero");
        // Kilometres over metres have no unit, and are a thousand times as many.
        let t = table(&rows, &with(Reference::Value(2, "x".into())));
        assert!(close(&t.rows[0].cells, &[Some(0.0), Some(400.0)]));
        assert_eq!(heads(&t), ["x", "y"]);
        assert_eq!(value(f64::NAN), "NaN");
    }

    #[test]
    fn rows_are_sorted_up_down_and_back() {
        let of = |id, name: &str, v: Option<f64>| {
            row(id, &format!("{name}/s/Run"), &[kpi("x", v, ""), kpi("n", 1.0, "")])
        };
        let rows = [of(1, "run 10", Some(2.0)), of(2, "run 2", None), of(3, "run 1", Some(3.0))];
        let ids = |view: &View| table(&rows, view).rows.iter().map(|r| r.id).collect::<Vec<_>>();
        let mut view = View::default();
        let column = Key::Column("x".into());
        assert_eq!(ids(&view), [1, 2, 3]);
        view.sort(column.clone());
        assert_eq!(ids(&view), [1, 3, 2]);
        view.sort(column.clone());
        assert_eq!(ids(&view), [3, 1, 2], "what is empty is the last either way");
        view.sort(column.clone());
        assert_eq!((ids(&view), &view.sorted), (vec![1, 2, 3], &None));
        view.sort(column);
        view.sort(Key::Label);
        assert_eq!(ids(&view), [3, 2, 1], "another one begins anew, and 10 is after 2");
        // What all is relative to is found where it went.
        view.relative = Some(Reference::Row(3));
        assert_eq!(table(&rows, &view).mark, Some(Mark { row: Some(0), column: None }));
        assert_eq!(cells(&table(&rows, &view))[0], [Some(1.0), Some(1.0)]);
    }
}
