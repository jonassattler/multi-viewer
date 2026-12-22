//! Finding every group and dataset of the file, on several threads: a file may hold hundreds
//! of thousands, and most of the time goes into reading their attributes for the unit.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Condvar, Mutex};

use hdf5_pure::AttrValue;
use regex::Regex;
use tsmodel::{DType, Error, Result, ValueTable};

use super::decode::{self, Codec};
use super::file::{located, Files, Opened};
use super::stored::Stored;
use super::{err, time};
use crate::Progress;

// --- what is found --------------------------------------------------------------------------

/// A dataset that is a series.
pub struct Found {
    pub name: String,
    pub dtype: DType,
    pub len: u64,
    pub unit: Option<String>,
    pub comment: Option<String>,
    pub alias: Option<String>,
    pub table: Option<ValueTable>,
    /// What there is to know of it as a time, where it is named like one.
    pub probe: Option<time::Probe>,
}

/// Datasets and groups that are no series, counted by why.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LeftOut {
    pub grids: usize,
    pub tables: usize,
    pub single: usize,
    pub other: usize,
    pub loops: usize,
}

impl LeftOut {
    pub fn add(&mut self, more: &LeftOut) {
        self.grids += more.grids;
        self.tables += more.tables;
        self.single += more.single;
        self.other += more.other;
        self.loops += more.loops;
    }

    /// "3 with two or more dimensions, 1 table"; None where nothing was left out.
    pub fn describe(&self) -> Option<String> {
        let count = |n: usize, one: &str, many: &str| {
            (n > 0).then(|| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") })
        };
        let parts = [
            count(self.grids, "dataset of several dimensions", "datasets of several dimensions"),
            count(self.tables, "table of records", "tables of records"),
            count(self.single, "single value", "single values"),
            count(self.other, "dataset of another kind", "datasets of other kinds"),
            count(self.loops, "link back to a group above it", "links back to a group above them"),
        ];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

pub struct Group {
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub found: Vec<Found>,
    pub left_out: LeftOut,
}

#[derive(Default)]
pub struct Tree {
    /// The root first, and every group after the one it is in.
    pub groups: Vec<Group>,
    pub warnings: Vec<String>,
}

// --- the walk -------------------------------------------------------------------------------

/// Datasets are looked at in batches of this many, so that one group of very many is shared
/// among the threads too.
const BATCH: usize = 256;
/// Groups nested deeper than this are not walked into.
const DEPTH_MAX: usize = 100;
/// A group linked from more places than this is not listed in all of them. Without a limit,
/// groups linking to each other in layers would be listed more often than there is memory for.
const TWICE_MAX: usize = 100;
/// How many objects that could not be read are named.
const NAMED_MAX: usize = 20;

/// The groups from the root to one, by where they are in the file.
struct Lineage {
    address: Option<u64>,
    above: Option<Arc<Lineage>>,
    depth: usize,
}

impl Lineage {
    fn holds(&self, address: u64) -> bool {
        let mut at = Some(self);
        while let Some(l) = at {
            if l.address == Some(address) {
                return true;
            }
            at = l.above.as_deref();
        }
        false
    }
}

enum Task {
    Group { id: usize, group: hdf5_pure::Group, above: Option<Arc<Lineage>> },
    Datasets { id: usize, list: Vec<(String, hdf5_pure::Dataset)> },
}

#[derive(Default)]
struct State {
    tasks: Vec<Task>,
    /// Tasks being worked on: they may add more.
    active: usize,
    tree: Tree,
    failed: usize,
    /// How often each group was come to, by where it is.
    seen: HashMap<u64, usize>,
    /// The files that virtual datasets have parts in and that are not there.
    missing: BTreeSet<String>,
}

struct Walk<'a> {
    at: &'a Opened,
    files: Files,
    state: Mutex<State>,
    changed: Condvar,
    /// What a time may be called besides "Time".
    names: Option<&'a Regex>,
    progress: &'a Progress,
}

pub fn walk(at: &Opened, names: Option<&Regex>, progress: &Progress) -> Result<Tree> {
    let root = at.file.root();
    // The root itself must be readable; what is below it may fail by parts.
    root.groups().map_err(err)?;
    let mut state = State::default();
    state.tree.groups.push(Group {
        name: String::new(),
        parent: None,
        children: Vec::new(),
        found: Vec::new(),
        left_out: LeftOut::default(),
    });
    state.tasks.push(Task::Group { id: 0, group: root, above: None });
    let walk = Walk {
        at,
        files: Files::default(),
        state: Mutex::new(state),
        changed: Condvar::new(),
        names,
        progress,
    };
    std::thread::scope(|s| {
        let workers: Vec<_> =
            (0..tsmodel::reader_threads()).map(|_| s.spawn(|| walk.work())).collect();
        // A panic is passed on here, with its own message.
        for w in workers {
            if let Err(panic) = w.join() {
                std::panic::resume_unwind(panic);
            }
        }
    });
    if progress.is_cancelled() {
        return Err(Error::format("closed while it was being opened"));
    }
    let mut state = state_of(walk.state.into_inner());
    if state.failed > NAMED_MAX {
        let more = state.failed - NAMED_MAX;
        state.tree.warnings.push(format!("{more} more objects cannot be read"));
    }
    state.tree.warnings.extend(missing_files(&state.missing));
    Ok(state.tree)
}

/// That files are missing which virtual datasets take values from: nothing else would tell the
/// fill value there from values that were measured.
fn missing_files(missing: &BTreeSet<String>) -> Option<String> {
    let named: Vec<String> = missing.iter().take(NAMED_MAX).map(|f| format!("\"{f}\"")).collect();
    let more = match missing.len() - named.len() {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let files = match missing.len() {
        0 => return None,
        1 => "a file that virtual datasets take values from is",
        _ => "files that virtual datasets take values from are",
    };
    let named = named.join(", ");
    Some(format!("{files} missing, and their fill value stands there instead: {named}{more}"))
}

/// What a lock guards, also after a thread panicked with it: the panic itself is reported.
fn state_of<T>(lock: std::result::Result<T, std::sync::PoisonError<T>>) -> T {
    lock.unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Counts a task as done however it ends, so that no thread waits for one that panicked.
struct Active<'a, 'b>(&'b Walk<'a>);

impl Drop for Active<'_, '_> {
    fn drop(&mut self) {
        let mut state = state_of(self.0.state.lock());
        state.active -= 1;
        if std::thread::panicking() {
            state.tasks.clear();
        }
        drop(state);
        self.0.changed.notify_all();
    }
}

impl State {
    /// Where a group is: "/run_1/engine", and "" for the root.
    fn path(&self, id: usize) -> String {
        let mut path = String::new();
        let mut at = Some(id);
        while let Some(g) = at.map(|i| &self.tree.groups[i]).filter(|g| g.parent.is_some()) {
            path = format!("/{}{path}", g.name);
            at = g.parent;
        }
        path
    }
}

impl Walk<'_> {
    fn work(&self) {
        loop {
            let task = {
                let mut state = state_of(self.state.lock());
                loop {
                    if self.progress.is_cancelled() {
                        state.tasks.clear();
                    }
                    // The last added first: batches of datasets, which hold the most memory.
                    if let Some(task) = state.tasks.pop() {
                        state.active += 1;
                        break task;
                    }
                    if state.active == 0 {
                        return;
                    }
                    state = state_of(self.changed.wait(state));
                }
            };
            let _active = Active(self);
            match task {
                Task::Group { id, group, above } => self.group(id, &group, above),
                Task::Datasets { id, list } => self.datasets(id, list),
            }
        }
    }

    fn failed(&self, id: usize, what: &str, e: &str) {
        let mut state = state_of(self.state.lock());
        state.failed += 1;
        if state.failed <= NAMED_MAX {
            let path = state.path(id);
            state.tree.warnings.push(format!("\"{path}/{what}\" cannot be read: {e}"));
        }
    }

    fn group(&self, id: usize, group: &hdf5_pure::Group, above: Option<Arc<Lineage>>) {
        let (groups, address) = located(|| group.iter_groups());
        let depth = above.as_ref().map_or(0, |l| l.depth + 1);
        if let Some(address) = address {
            let looping = above.as_ref().is_some_and(|l| l.holds(address));
            let mut state = state_of(self.state.lock());
            let seen = state.seen.entry(address).or_default();
            *seen += 1;
            if looping || *seen > TWICE_MAX {
                state.tree.groups[id].left_out.loops += 1;
                return;
            }
        }
        if depth > DEPTH_MAX {
            self.failed(id, "", "the groups are nested too deeply");
            return;
        }
        match groups {
            Ok(groups) => {
                let lineage = Arc::new(Lineage { address, above, depth });
                let mut state = state_of(self.state.lock());
                for (name, group) in groups {
                    // MATLAB's own: what cells and objects refer to, under names it made up.
                    if id == 0 && matches!(name.as_str(), "#refs#" | "#subsystem#") {
                        continue;
                    }
                    let child = state.tree.groups.len();
                    state.tree.groups.push(Group {
                        name,
                        parent: Some(id),
                        children: Vec::new(),
                        found: Vec::new(),
                        left_out: LeftOut::default(),
                    });
                    state.tree.groups[id].children.push(child);
                    let above = Some(lineage.clone());
                    state.tasks.push(Task::Group { id: child, group, above });
                }
            }
            Err(e) => self.failed(id, "", &e.to_string()),
        }
        match group.iter_datasets() {
            Ok(mut datasets) => {
                let mut state = state_of(self.state.lock());
                while datasets.len() > 0 {
                    let list = datasets.by_ref().take(BATCH).collect();
                    state.tasks.push(Task::Datasets { id, list });
                }
            }
            // The same again where the groups could not be listed either.
            Err(e) => self.failed(id, "", &e.to_string()),
        }
        self.changed.notify_all();
    }

    fn datasets(&self, id: usize, list: Vec<(String, hdf5_pure::Dataset)>) {
        let n = list.len();
        let mut found = Vec::with_capacity(n);
        let mut left_out = LeftOut::default();
        let mut missing = BTreeSet::new();
        let folder = state_of(self.state.lock()).path(id);
        for (name, data) in list {
            match self.look(name, &folder, data, &mut missing) {
                Ok(Look::Series(s)) => found.push(s),
                Ok(Look::Grid) => left_out.grids += 1,
                Ok(Look::Table) => left_out.tables += 1,
                Ok(Look::Single) => left_out.single += 1,
                Ok(Look::Other) => left_out.other += 1,
                Err((name, e)) => self.failed(id, &name, &e.to_string()),
            }
        }
        self.progress.add(n);
        let mut state = state_of(self.state.lock());
        state.missing.append(&mut missing);
        let group = &mut state.tree.groups[id];
        group.found.append(&mut found);
        group.left_out.add(&left_out);
    }

    /// What the dataset of this name in `folder` is. Files it needs that are not there are
    /// added to `missing`.
    fn look(
        &self,
        name: String,
        folder: &str,
        data: hdf5_pure::Dataset,
        missing: &mut BTreeSet<String>,
    ) -> std::result::Result<Look, (String, Error)> {
        let path = format!("{folder}/{name}");
        match Stored::of(&self.files, self.at, &path, data, 0) {
            Ok(stored) => {
                let found = look(name, &stored, &self.files, self.names)?;
                if matches!(found, Look::Series(_)) {
                    missing.extend(stored.missing(&self.files).map(str::to_owned));
                }
                Ok(found)
            }
            Err(e) => Err((name, e)),
        }
    }
}

/// What one dataset is; handed on at once, so that the size of it does not matter.
#[allow(clippy::large_enum_variant)]
enum Look {
    Series(Found),
    Grid,
    Table,
    Single,
    Other,
}

/// The dimension the values are along, of a dataset that is a series: of a shape like
/// 1×N×1 the one that is not 1.
pub fn axis(shape: &[u64]) -> Option<usize> {
    match shape {
        [] => None,
        [_] => Some(0),
        _ => {
            let mut long = shape.iter().enumerate().filter(|(_, &n)| n != 1).map(|(i, _)| i);
            long.next().filter(|_| long.next().is_none())
        }
    }
}

fn look(
    name: String,
    stored: &Stored,
    files: &Files,
    names: Option<&Regex>,
) -> std::result::Result<Look, (String, Error)> {
    let (data, shape) = (&stored.data, &stored.shape);
    let Some(axis) = axis(shape) else {
        let single = shape.iter().all(|&n| n == 1);
        return Ok(if single { Look::Single } else { Look::Grid });
    };
    let datatype = match data.datatype() {
        Ok(t) => t,
        Err(e) => return Err((name, err(e))),
    };
    let codec = match Codec::of(&datatype) {
        Ok(c) => c,
        Err(decode::NoSeries::Records) => return Ok(Look::Table),
        Err(decode::NoSeries::Grid) => return Ok(Look::Grid),
        Err(decode::NoSeries::Other) => return Ok(Look::Other),
    };
    // Attributes that cannot be read leave the series without a unit, not out.
    let attrs = data.attrs().unwrap_or_default();
    let text = |wanted: &str| text_of(&attrs, wanted);
    // MATLAB's text is a column of character codes, and an empty array a dataset of its size.
    let matlab_text = text("MATLAB_class").is_some_and(|c| c == "char");
    let matlab_empty = attrs.get("MATLAB_empty").and_then(AttrValue::as_u64) == Some(1);
    // A dimension that netCDF has no values of.
    let dimension = text("NAME").is_some_and(|n| n.starts_with("This is a netCDF dimension but"));
    if matlab_text || matlab_empty || dimension {
        return Ok(Look::Other);
    }
    let len = shape[axis];
    let unit = text("unit").or_else(|| text("units")).map(mended);
    let comment =
        ["description", "comment", "long_name"].into_iter().find_map(text).filter(|c| *c != name);
    let alias = alias_of(&attrs).filter(|a| *a != name);
    let (dtype, table) = codec.describe();
    let numeric = dtype.is_numeric() && dtype != DType::Bool && table.is_none();
    let value = |i: u64| stored.read(files, Some(i..i + 1));
    let probe =
        numeric.then(|| time::Probe::of(&name, unit.as_deref(), len, names, value)).flatten();
    Ok(Look::Series(Found { name, dtype, len, unit, comment, alias, table, probe }))
}

/// The text of an attribute, whatever the capitals in its name; None where it has none.
fn text_of(attrs: &HashMap<String, AttrValue>, wanted: &str) -> Option<String> {
    first_text(attrs, |name| name.eq_ignore_ascii_case(wanted).then_some(0))
}

/// The other name of a dataset: the text of the attribute `Alias`, or else of one whose name
/// says as much, such as `alias_name`, `SignalAlias` or `Display Name`.
fn alias_of(attrs: &HashMap<String, AttrValue>) -> Option<String> {
    let text = first_text(attrs, |name| {
        let letters = name.chars().filter(|c| c.is_alphanumeric());
        match &*letters.collect::<String>().to_lowercase() {
            "alias" => Some(0),
            "aliases" | "aliasname" => Some(1),
            other if other.contains("alias") => Some(2),
            "displayname" => Some(3),
            _ => None,
        }
    })?;
    // It is written in a line.
    Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The first text there is in the attributes that `rank` picks by their names, those with the
/// least of it first.
fn first_text(
    attrs: &HashMap<String, AttrValue>,
    rank: impl Fn(&str) -> Option<u8>,
) -> Option<String> {
    let mut named: Vec<(u8, &String, &AttrValue)> =
        attrs.iter().filter_map(|(name, value)| Some((rank(name)?, name, value))).collect();
    // `Unit` and `UNIT` on one dataset: the same one every time.
    named.sort_by_key(|&(rank, name, _)| (rank, name));
    named.into_iter().find_map(|(_, _, value)| {
        let text = value.as_strings()?.first()?;
        let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
        (!text.is_empty()).then(|| text.to_owned())
    })
}

/// A unit written in Latin-1, whose `°` or `µ` the reader could not make out. Which of the
/// two it was follows from what is after it.
fn mended(unit: String) -> String {
    let Some(rest) = unit.strip_prefix('\u{FFFD}') else { return unit };
    match rest.chars().next() {
        Some('C' | 'F' | 'c' | 'f') | None => format!("°{rest}"),
        Some(c) if c.is_alphabetic() => format!("µ{rest}"),
        _ => unit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_dimension_is_one_that_is_not_one() {
        assert_eq!(axis(&[5]), Some(0));
        assert_eq!(axis(&[1]), Some(0));
        assert_eq!(axis(&[0]), Some(0));
        assert_eq!(axis(&[5, 1]), Some(0));
        assert_eq!(axis(&[1, 5]), Some(1));
        assert_eq!(axis(&[1, 5, 1]), Some(1));
        assert_eq!(axis(&[0, 1]), Some(0));
        for none in [&[][..], &[1, 1], &[2, 5], &[0, 0], &[2, 1, 2]] {
            assert_eq!(axis(none), None, "{none:?}");
        }
    }

    #[test]
    fn units_of_latin_1_are_mended() {
        assert_eq!(mended("\u{FFFD}C".into()), "°C");
        assert_eq!(mended("\u{FFFD}m".into()), "µm");
        assert_eq!(mended("m/s\u{FFFD}".into()), "m/s\u{FFFD}");
        assert_eq!(mended("V".into()), "V");
    }

    #[test]
    fn an_alias_is_found_by_about_its_name() {
        let of = |attrs: &[(&str, &str)]| {
            let text = |v: &str| AttrValue::String(v.to_owned());
            alias_of(&attrs.iter().map(|&(name, v)| (name.to_owned(), text(v))).collect())
        };
        for name in ["Alias", "ALIAS", "alias_name", "SignalAlias", "Aliases", "Display Name"] {
            assert_eq!(
                of(&[("Unit", "V"), (name, " Oil \n temperature\0")]).unwrap(),
                "Oil temperature"
            );
        }
        assert_eq!(of(&[("Unit", "V"), ("Name", "x"), ("Alias", " ")]), None);
        // The one that is called just that, before others.
        let all = [("a_alias", "3"), ("Display name", "4"), ("alias", "1"), ("alias_name", "2")];
        assert_eq!(of(&all).unwrap(), "1");
        assert_eq!(of(&all[..2]).unwrap(), "3");
        let number = HashMap::from([("alias".to_owned(), AttrValue::F64(1.5))]);
        assert_eq!(alias_of(&number), None);
    }

    #[test]
    fn missing_files_are_named() {
        let files = |n: usize| (0..n).map(|i| format!("{i:02}.h5")).collect::<BTreeSet<_>>();
        assert_eq!(missing_files(&files(0)), None);
        assert_eq!(
            missing_files(&files(1)).unwrap(),
            "a file that virtual datasets take values from is missing, and their fill value \
             stands there instead: \"00.h5\""
        );
        assert!(missing_files(&files(23)).unwrap().ends_with("\"19.h5\" and 3 more"));
    }

    #[test]
    fn what_is_left_out_is_put_into_words() {
        assert_eq!(LeftOut::default().describe(), None);
        let some = LeftOut { grids: 2, tables: 1, ..Default::default() };
        assert_eq!(
            some.describe().unwrap(),
            "2 datasets of several dimensions, 1 table of records"
        );
    }
}
