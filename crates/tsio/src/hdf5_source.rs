//! HDF5 into the internal model: every group becomes a group, every one-dimensional dataset
//! a series.
//!
//! - **One-dimensional** is also N×1 and 1×N, the only way MATLAB stores a vector. Datasets
//!   of more dimensions and single values are not listed; the group and the file say how many
//!   there are.
//! - **Compound types** make a series of records, which is for the scripts: which of its fields
//!   is meant nobody but the user knows. A field that is a reference or of a variable length is
//!   not read, and the others are.
//! - **Time** is a one-dimensional dataset called "Time" (in any capitalisation) with as many
//!   values as the series, looked for in the series' group, then in the one above, and so on
//!   to the root ([`time`]). Failing that, one named like a time (`t`, `timestamp`, …) is
//!   taken and flagged, and failing that the sample index.
//! - **Links**: an object with several names is listed under each. A soft link is not listed,
//!   as the reader does not tell of them; what it points to is, at its own place.
//! - **Units** come from the attribute `Unit` or `Units`, in any capitalisation, and an alias
//!   from one that is called `Alias`, or about that.
//! - **Virtual** datasets are read from the datasets they are made of, in this file or in
//!   others beside it ([`stored`]).
//!
//! Opening walks the whole file ([`walk`]), but reads only its structure and the first value
//! of each time; a series is read when asked for. The file is memory-mapped, so hundreds of
//! thousands of datasets are listed in about a second.

mod decode;
mod file;
mod mapping;
mod stored;
mod time;
mod walk;

use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use hdf5_pure::{AttrValue, Datatype, Layout};
use regex::Regex;
use tsmodel::{
    Context, Dataset, Error, GroupId, GroupKind, Item, MetaValue, Metadata, Origin, Quantity,
    Result, SeriesId, SeriesInfo, Source, TimeBase, TimeBaseId, TimeKind, Unit, Values,
};

use crate::Progress;
use file::{Files, Opened};
use stored::Stored;
use time::Clock;
use walk::{Found, LeftOut};

/// What every HDF5 file has at 0, 512, 1024, 2048, …: what is before it is the user's.
pub const SIGNATURE: &[u8; 8] = b"\x89HDF\r\n\x1a\n";

pub struct Hdf5Source {
    main: Opened,
    /// How many of the dataset's series and groups are the file's; overlays add more.
    series: usize,
    groups: usize,
    /// The time bases whose values are not simply a dataset's: its series, and what makes
    /// seconds of them.
    clocks: HashMap<TimeBaseId, (SeriesId, Clock)>,
}

fn err(e: hdf5_pure::Error) -> Error {
    match e {
        hdf5_pure::Error::Io(io) => Error::Io(io),
        e => Error::Format(e.to_string()),
    }
}

/// `work`, with a panic in it -- the file may hold anything -- made an error.
fn guarded<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| {
        Err(Error::format("the HDF5 reader stopped on an unexpected structure in the file"))
    })
}

/// `names` is what its times may be called besides "Time".
pub fn open(
    path: &Path,
    names: Option<&Regex>,
    progress: &Progress,
) -> Result<(Dataset, Arc<dyn Source>)> {
    guarded(|| {
        let mut warnings = Vec::new();
        let main = Opened::open(path, &mut warnings)?;
        let (mut ds, clocks) = describe(&main, Origin::from_path(path, "HDF5"), names, progress)?;
        ds.warnings.splice(0..0, warnings);
        let (series, groups) = (ds.series.len(), ds.groups.len());
        Ok((ds, Arc::new(Hdf5Source { main, series, groups, clocks }) as Arc<dyn Source>))
    })
}

/// The dataset's time bases whose values need converting.
type Clocks = HashMap<TimeBaseId, (SeriesId, Clock)>;

fn describe(
    main: &Opened,
    origin: Origin,
    names: Option<&Regex>,
    progress: &Progress,
) -> Result<(Dataset, Clocks)> {
    let file = &main.file;
    let mut ds = Dataset::new(origin);
    match file.root().attrs() {
        Ok(attrs) => ds.metadata = metadata_of(attrs),
        Err(e) => ds.warnings.push(format!("the file's attributes cannot be read: {e}")),
    }
    let version = file.superblock().version().get();
    ds.metadata.insert("HDF5 superblock version".into(), MetaValue::UInt(version.into()));

    let mut tree = walk::walk(main, names, progress)?;
    // Members come in the order they are stored in; names are what a person looks by.
    for g in &mut tree.groups {
        g.found.sort_by(|a, b| natural(&a.name, &b.name));
    }
    let names: Vec<String> = tree.groups.iter().map(|g| g.name.clone()).collect();
    for g in &mut tree.groups {
        g.children.sort_by(|&a, &b| natural(&names[a], &names[b]));
    }

    // Groups with a series somewhere below them, in the order the tree lists them.
    let mut left_out = LeftOut::default();
    let mut filled = vec![false; tree.groups.len()];
    for i in (0..tree.groups.len()).rev() {
        // A group comes after its parent.
        left_out.add(&tree.groups[i].left_out);
        filled[i] |= !tree.groups[i].found.is_empty();
        if let (true, Some(parent)) = (filled[i], tree.groups[i].parent) {
            filled[parent] = true;
        }
    }
    ds.series.reserve_exact(tree.groups.iter().map(|g| g.found.len()).sum());
    let mut probes: Vec<Vec<time::Candidate>> = Vec::new();
    probes.resize_with(tree.groups.len(), Vec::new);
    let mut stack: Vec<(usize, Option<GroupId>)> = vec![(0, None)];
    let mut place: Vec<usize> = Vec::with_capacity(ds.series.capacity());
    while let Some((i, parent)) = stack.pop() {
        let node = &mut tree.groups[i];
        let group = (i > 0).then(|| {
            let g = ds.add_group(&node.name, GroupKind::Folder, parent);
            if let Some(text) = node.left_out.describe() {
                let metadata = &mut ds.groups[g.0 as usize].metadata;
                metadata.insert("not listed".into(), MetaValue::Text(text));
            }
            g
        });
        for found in std::mem::take(&mut node.found) {
            let Found { name, dtype, len, unit, comment, alias, table, probe } = found;
            // Its time is looked for below, when every group's are known.
            let mut s = SeriesInfo::new(SeriesId(0), &name, dtype, len, TimeBaseId(0));
            s.group = group;
            s.unit = Unit::from_option(unit.as_deref());
            s.comment = comment;
            s.alias = alias;
            s.value_table = table;
            let id = ds.add_series(s);
            place.push(i);
            if let Some(probe) = probe {
                probes[i].push(time::Candidate { id, len, probe });
            }
        }
        stack.extend(node.children.iter().rev().filter(|&&c| filled[c]).map(|&c| (c, group)));
    }
    if let Some(text) = left_out.describe() {
        ds.metadata.insert("not listed".into(), MetaValue::Text(text));
    }
    if ds.series.is_empty() {
        ds.warnings.push(match left_out.describe() {
            Some(text) => format!("no one-dimensional dataset in the file, only {text}"),
            None => "no dataset in the file".into(),
        });
    }
    ds.warnings.append(&mut tree.warnings);
    let clocks = assign_times(&mut ds, &tree.groups, &place, probes);
    Ok((ds, clocks))
}

/// Give every series its time, and every time its base. `place` is the group of each series
/// in the walked tree, `probes` the possible times in each of those groups.
fn assign_times(
    ds: &mut Dataset,
    groups: &[walk::Group],
    place: &[usize],
    mut probes: Vec<Vec<time::Candidate>>,
) -> Clocks {
    for list in &mut probes {
        // The best name first; of two as good, the first in the tree.
        list.sort_by_key(|c| std::cmp::Reverse(c.probe.score));
    }
    // Where the recording starts: the earliest of the times that say when they were.
    let absolute = |c: &time::Candidate| c.probe.clock.as_ref().and_then(|c| c.start_ns);
    // Only times that are used count, so this is settled after each series has its own.
    let mut chosen: HashMap<(usize, u64), Option<SeriesId>> = HashMap::new();
    let mut by_id: HashMap<SeriesId, &time::Candidate> = HashMap::new();
    for (i, s) in ds.series.iter().enumerate() {
        chosen.entry((place[i], s.len)).or_insert_with(|| {
            let found = time::find(groups, &probes, place[i], s.len)?;
            by_id.insert(found.id, found);
            Some(found.id)
        });
    }
    let start = by_id.values().filter_map(|c| absolute(c)).min();
    ds.start_time_ns = start;

    let mut clocks = HashMap::new();
    let mut of_time: HashMap<SeriesId, TimeBaseId> = HashMap::new();
    let mut of_group: HashMap<(usize, u64), TimeBaseId> = HashMap::new();
    for (i, &at) in place.iter().enumerate() {
        let key = (at, ds.series[i].len);
        let base = match of_group.get(&key) {
            Some(&base) => base,
            None => {
                let base = match chosen[&key] {
                    None => {
                        let note = time::none_found(ds, groups, &probes, at, key.1);
                        ds.add_time_base(TimeBase::index(TimeBaseId(0), "sample", key.1, &note))
                    }
                    Some(id) => match of_time.get(&id) {
                        Some(&base) => base,
                        None => {
                            let candidate = by_id[&id];
                            let (tb, clock) = time_base(ds, candidate, start);
                            let base = ds.add_time_base(tb);
                            if let Some(clock) = clock {
                                clocks.insert(base, (id, clock));
                            }
                            of_time.insert(id, base);
                            ds.series[id.0 as usize].is_master = true;
                            base
                        }
                    },
                };
                of_group.insert(key, base);
                base
            }
        };
        ds.series[i].time_base = base;
    }
    clocks
}

/// The time base a candidate makes, and how its values become seconds where they are not
/// already.
fn time_base(
    ds: &Dataset,
    candidate: &time::Candidate,
    start: Option<i64>,
) -> (TimeBase, Option<Clock>) {
    let s = &ds.series[candidate.id.0 as usize];
    let path = path_of(ds, candidate.id);
    let mut tb = TimeBase::index(TimeBaseId(0), &s.name, s.len, "");
    tb.quantity = Quantity::Time;
    tb.confidence = candidate.probe.confidence();
    tb.note = Some(candidate.probe.note(&path));
    let clock = candidate.probe.clock.clone().map(|c| c.after(start));
    match clock.filter(|c| !c.is_seconds()) {
        Some(clock) => {
            tb.kind = TimeKind::Source;
            tb.unit = Unit::from_raw("s");
            (tb, Some(clock))
        }
        None => {
            tb.kind = TimeKind::Series(candidate.id);
            tb.unit = if s.unit.is_none() && candidate.probe.clock.is_some() {
                Unit::from_raw("s")
            } else {
                s.unit.clone()
            };
            (tb, None)
        }
    }
}

/// Where a group is in the file: "/run_1/engine".
fn group_path(ds: &Dataset, mut group: Option<GroupId>) -> String {
    let mut names: Vec<&str> = Vec::new();
    while let Some(g) = group.and_then(|g| ds.group(g)) {
        names.push(&g.name);
        group = g.parent;
    }
    names.iter().rev().fold(String::new(), |path, name| path + "/" + name)
}

/// Where a series is in the file: "/run_1/engine/speed".
fn path_of(ds: &Dataset, id: SeriesId) -> String {
    ds.series(id).map_or_else(String::new, |s| group_path(ds, s.group) + "/" + &s.name)
}

/// Names as a person orders them: without regard to capitals, and numbers by their value, so
/// run_2 is before run_10.
fn natural(a: &str, b: &str) -> Ordering {
    /// The number a text begins with, without its leading zeros, and what is after it.
    fn number(text: &str) -> (&str, &str) {
        let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
        (text[..end].trim_start_matches('0'), &text[end..])
    }
    let (mut x, mut y) = (a, b);
    loop {
        let (Some(p), Some(q)) = (x.chars().next(), y.chars().next()) else {
            return x.len().cmp(&y.len()).then_with(|| a.cmp(b));
        };
        let order = if p.is_ascii_digit() && q.is_ascii_digit() {
            let ((m, after_x), (n, after_y)) = (number(x), number(y));
            (x, y) = (after_x, after_y);
            m.len().cmp(&n.len()).then_with(|| m.cmp(n))
        } else {
            (x, y) = (&x[p.len_utf8()..], &y[q.len_utf8()..]);
            match p.is_ascii() && q.is_ascii() {
                true => p.to_ascii_lowercase().cmp(&q.to_ascii_lowercase()),
                false => p.to_lowercase().cmp(q.to_lowercase()),
            }
        };
        if order.is_ne() {
            return order;
        }
    }
}

// --- attributes -----------------------------------------------------------------------------

/// An array attribute longer than this is cut: the panel shows it on a few lines.
const LIST_MAX: usize = 100;

fn metadata_of(attrs: HashMap<String, AttrValue>) -> Metadata {
    attrs.into_iter().map(|(name, value)| (name, value_of(&value))).collect()
}

fn value_of(value: &AttrValue) -> MetaValue {
    fn list<T>(items: &[T], one: impl Fn(&T) -> MetaValue) -> MetaValue {
        if let [only] = items {
            return one(only);
        }
        let mut out: Vec<MetaValue> = items.iter().take(LIST_MAX).map(one).collect();
        if items.len() > LIST_MAX {
            out.push(MetaValue::Text(format!("… ({} values)", items.len())));
        }
        MetaValue::List(out)
    }
    if let Some(texts) = value.as_strings() {
        return list(texts, |t| MetaValue::Text(t.trim_end_matches('\0').to_owned()));
    }
    match value {
        AttrValue::F32(v) => MetaValue::Float(shortest(*v)),
        AttrValue::F32Array(v) => list(v, |&v| MetaValue::Float(shortest(v))),
        AttrValue::F64(v) => MetaValue::Float(*v),
        AttrValue::F64Array(v) => list(v, |&v| MetaValue::Float(v)),
        AttrValue::U64(v) => MetaValue::UInt(*v),
        AttrValue::U64Array(v) => list(v, |&v| MetaValue::UInt(v)),
        other => match other.to_i64s() {
            Some(v) => list(&v, |&v| MetaValue::Int(v)),
            None => MetaValue::Text(format!("{other:?}")),
        },
    }
}

/// An f32 as the f64 that is written as shortly: 0.1 stays 0.1.
fn shortest(v: f32) -> f64 {
    v.to_string().parse().unwrap_or(f64::from(v))
}

// --- reading --------------------------------------------------------------------------------

impl Hdf5Source {
    fn dataset(&self, files: &Files, ds: &Dataset, id: SeriesId) -> Result<Stored> {
        if id.0 as usize >= self.series {
            return Err(Error::UnknownSeries(id.0));
        }
        let path = path_of(ds, id);
        let data = self.main.file.dataset(&path).map_err(err)?;
        Stored::of(files, &self.main, &path, data, 0)
    }

    fn read(&self, ds: &Dataset, id: SeriesId, range: Option<Range<u64>>) -> Result<Values> {
        guarded(|| {
            let files = Files::default();
            let read = self.dataset(&files, ds, id).and_then(|stored| stored.read(&files, range));
            // The main one is asked by who reads this.
            files.check()?;
            Ok(read?.into())
        })
    }
}

/// What a virtual dataset is made of, each dataset on a line, and those that are missing
/// marked.
fn parts_of(stored: &Stored, files: &Files) -> MetaValue {
    let (parts, all) = stored.parts(files, LIST_MAX);
    let left = all - parts.len();
    let line = |(part, there)| if there { part } else { format!("{part} (missing)") };
    let mut lines: Vec<MetaValue> = parts.into_iter().map(line).map(MetaValue::Text).collect();
    if left > 0 {
        lines.push(MetaValue::Text(format!("… and {left} more")));
    }
    MetaValue::List(lines)
}

fn storage_of(stored: &Stored) -> Option<String> {
    if stored.is_virtual() {
        return Some("virtual".into());
    }
    let data = &stored.data;
    Some(match data.layout().ok()? {
        Layout::Compact { .. } => "compact".into(),
        Layout::Contiguous { .. } => "contiguous".into(),
        Layout::Chunked { chunk_shape, .. } => {
            let mut text = format!("chunks of {}", dimensions(&chunk_shape));
            for f in data.filter_pipeline().unwrap_or_default() {
                text.push_str(&format!(", {}", f.to_string().replace(" [optional]", "")));
            }
            text
        }
        _ => return None,
    })
}

fn dimensions(shape: &[u64]) -> String {
    shape.iter().map(u64::to_string).collect::<Vec<_>>().join(" × ")
}

/// The attributes an object has that have no value to show, by what they are instead.
fn unreadable(
    attrs: &Metadata,
    types: std::result::Result<HashMap<String, Datatype>, hdf5_pure::Error>,
) -> Vec<(String, MetaValue)> {
    let types = types.unwrap_or_default().into_iter();
    let left = types.filter(|(name, _)| !attrs.contains_key(name));
    left.map(|(name, t)| (name, MetaValue::Text(format!("({})", t)))).collect()
}

impl Source for Hdf5Source {
    fn check(&self) -> Result<()> {
        self.main.bytes.check()
    }

    fn read_series(
        &self,
        ctx: &dyn Context,
        id: SeriesId,
        range: Option<Range<u64>>,
    ) -> Result<Values> {
        self.read(&ctx.dataset(), id, range)
    }

    fn read_time(
        &self,
        ctx: &dyn Context,
        id: TimeBaseId,
        range: Option<Range<u64>>,
    ) -> Result<Vec<f64>> {
        let (series, clock) = self.clocks.get(&id).ok_or(Error::UnknownTimeBase(id.0))?;
        let values = self.read(&ctx.dataset(), *series, range)?;
        clock.seconds(&values.data).ok_or_else(|| Error::format("the time is not numeric"))
    }

    fn read_metadata(&self, ctx: &dyn Context, of: Item) -> Result<Option<Metadata>> {
        let ds = ctx.dataset();
        guarded(|| match of {
            Item::Group(id) if id.0 as usize >= self.groups => Ok(None),
            Item::Group(id) => {
                let path = group_path(&ds, Some(id));
                let group = self.main.file.group(&path).map_err(err)?;
                let mut out = metadata_of(group.attrs().map_err(err)?);
                out.extend(unreadable(&out, group.attr_datatypes()));
                out.insert("HDF5 path".into(), MetaValue::Text(path));
                Ok(Some(out))
            }
            Item::Series(id) => {
                let files = Files::default();
                let stored = self.dataset(&files, &ds, id)?;
                let data = &stored.data;
                let mut out = metadata_of(data.attrs().map_err(err)?);
                out.extend(unreadable(&out, data.attr_datatypes()));
                let mut put = |name: &str, text: String| {
                    out.insert(name.into(), MetaValue::Text(text));
                };
                put("HDF5 path", path_of(&ds, id));
                put("HDF5 type", data.datatype().map_err(err)?.to_string());
                put("HDF5 shape", dimensions(&stored.shape));
                if let Some(storage) = storage_of(&stored) {
                    put("HDF5 storage", storage);
                }
                if stored.is_virtual() {
                    out.insert("HDF5 parts".into(), parts_of(&stored, &files));
                }
                Ok(Some(out))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_ordered_as_a_person_would() {
        let mut names = ["run_10", "Run_2", "run_1", "b", "A", "run_002", "run", "2x", "10x"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["2x", "10x", "A", "b", "run", "run_1", "Run_2", "run_002", "run_10"]);
    }

    #[test]
    fn a_short_float_stays_short() {
        assert_eq!(shortest(0.1), 0.1);
        assert!(shortest(f32::NAN).is_nan());
        assert_eq!(shortest(f32::INFINITY), f64::INFINITY);
    }
}
