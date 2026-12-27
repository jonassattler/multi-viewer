//! What a script is told of what it runs on, and what it can ask of the viewer while it does: the
//! samples of its source and of the other series of the file, and what the file says of them.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{json, Map, Value};
use tsmodel::records::{Kind, Layout};
use tsmodel::{
    Data, Dataset, DatasetHandle, F64s, GroupId, Item, MetaValue, Metadata, SeriesId, SeriesInfo,
    TimeData, Unit, Values, VarArray,
};

use super::made::{time_unit, unit_text, Analysis, Shape};
use super::python::{Reply, Sent, Viewer};
use super::ValueKind;
use crate::names::Name;
use crate::search::Pattern;

fn meta_json(v: &MetaValue) -> Value {
    match v {
        MetaValue::Bool(v) => json!(v),
        MetaValue::Int(v) => json!(v),
        MetaValue::UInt(v) => json!(v),
        MetaValue::Float(v) => json!(v),
        MetaValue::Text(v) => json!(v),
        MetaValue::Bytes(_) => json!(v.to_string()),
        MetaValue::List(items) => items.iter().map(meta_json).collect(),
        MetaValue::Map(map) => metadata_json(map),
    }
}

fn metadata_json(m: &Metadata) -> Value {
    Value::Object(m.iter().map(|(k, v)| (k.clone(), meta_json(v))).collect())
}

/// The names of the groups a series is in, the outermost first.
fn groups_of(ds: &Dataset, group: Option<GroupId>) -> Vec<&str> {
    crate::app::groups_to(ds, group)
}

/// Whether a series is in a group, or in one within that.
pub fn is_in(ds: &Dataset, s: &SeriesInfo, group: GroupId) -> bool {
    let above = |g: &GroupId| ds.group(*g).and_then(|g| g.parent);
    // No more than there are groups: a file that is wrong could have them in one another.
    std::iter::successors(s.group, above).take(ds.groups.len()).any(|g| g == group)
}

/// The file at the end of what a script runs on, as the user has it.
#[derive(Clone)]
pub struct File {
    pub handle: Arc<DatasetHandle>,
    pub name: String,
    /// The units assigned by hand, and what the user calls its series.
    pub units: HashMap<SeriesId, Unit>,
    pub aliases: HashMap<SeriesId, String>,
}

impl File {
    fn unit(&self, s: &SeriesInfo) -> String {
        unit_text(self.units.get(&s.id).unwrap_or(&s.unit))
    }

    /// What a script is told of a series without asking.
    fn brief(&self, s: &SeriesInfo) -> Map<String, Value> {
        let alias = self.aliases.get(&s.id).map(String::as_str).unwrap_or_default();
        let told = [
            ("name", json!(s.name)),
            ("alias", json!(alias)),
            ("unit", json!(self.unit(s))),
            ("is_number", json!(s.dtype.is_plottable())),
            ("holds", json!(ValueKind::of(s.dtype).name())),
            ("is_time", json!(s.is_master)),
        ];
        told.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
    }

    /// The same and what else there is, but for what has to be read for it.
    pub fn told(&self, ds: &Dataset, id: SeriesId) -> Map<String, Value> {
        let Some(s) = ds.series(id) else { return Map::new() };
        let mut out = self.brief(s);
        let mut put = |k: &str, v: Value| out.insert(k.to_owned(), v);
        put("kind", json!("series"));
        put("file", json!(self.name));
        put("start_time", json!(ds.start_time_ns.map(|ns| ns as f64 * 1e-9)));
        put("comment", json!(s.comment.as_deref().unwrap_or_default()));
        put("groups", json!(groups_of(ds, s.group)));
        put("time_unit", json!(ds.time_base(s.time_base).map(time_unit).unwrap_or_default()));
        out
    }

    /// What there is to say of something that was made of a group or of all of the file: where it is
    /// from.
    pub fn told_of(&self, ds: &Dataset, group: Option<GroupId>) -> Map<String, Value> {
        let told = json!({
            "kind": "series",
            "is_time": false,
            "file": self.name,
            "start_time": ds.start_time_ns.map(|ns| ns as f64 * 1e-9),
            "comment": "",
            "groups": groups_of(ds, group),
            "metadata": {},
        });
        let Value::Object(told) = told else { unreachable!("made as an object") };
        told
    }

    /// Everything the file says of one of its things, what is kept in it and only read when it is
    /// asked for among it.
    fn metadata(&self, own: &Metadata, of: Item) -> Result<Value, String> {
        let mut all = own.clone();
        let more = self.handle.metadata(of).map_err(|e| e.to_string())?;
        all.extend(more.unwrap_or_default());
        Ok(metadata_json(&all))
    }

    fn about(&self, header: &Map<String, Value>) -> Result<Reply, String> {
        let ds = self.handle.dataset();
        let number = |key: &str| header.get(key).and_then(Value::as_u64).map(|n| n as u32);
        let mut reply = Map::new();
        if let Some(group) = number("group") {
            let group = ds.group(GroupId(group)).ok_or("there is no such group")?;
            let all = self.metadata(&group.metadata, Item::Group(group.id))?;
            reply.insert("metadata".into(), all);
        } else {
            let id = SeriesId(number("series").ok_or("which series is not said")?);
            let s = ds.series(id).ok_or("there is no such series")?;
            let mut told = self.told(&ds, id);
            told.insert("metadata".into(), self.metadata(&s.metadata, Item::Series(id))?);
            reply.insert("told".into(), Value::Object(told));
        }
        Ok(Reply { header: reply, arrays: Vec::new() })
    }

    /// The whole file, but for the metadata of its groups and series, and its samples.
    fn all(&self) -> Reply {
        let ds = self.handle.dataset();
        let groups: Vec<Value> = ds
            .groups
            .iter()
            .map(|g| {
                json!({
                    "name": g.name,
                    "path": groups_of(&ds, Some(g.id)),
                    "comment": g.comment.as_deref().unwrap_or_default(),
                    "parent": g.parent.map(|p| p.0),
                })
            })
            .collect();
        let series: Vec<Value> = ds.series.iter().map(|s| self.brief(s).into()).collect();
        let within: Vec<Option<u32>> = ds.series.iter().map(|s| s.group.map(|g| g.0)).collect();
        let header = json!({
            "name": self.name,
            "format": ds.origin.format,
            "start_time": ds.start_time_ns.map(|ns| ns as f64 * 1e-9),
            "metadata": metadata_json(&ds.metadata),
            "groups": groups,
            "series": series,
            "within": within,
        });
        let Value::Object(header) = header else { unreachable!("made as an object") };
        Reply { header, arrays: Vec::new() }
    }

    /// The series a search finds by their names or their aliases, in the order of the file; with a
    /// group only those in that, or in a group within it.
    pub fn find(&self, pattern: &str, within: Option<GroupId>) -> Vec<SeriesId> {
        let pattern = Pattern::new(pattern, false);
        let ds = self.handle.dataset();
        let found = |s: &&SeriesInfo| {
            let alias = self.aliases.get(&s.id).map(String::as_str);
            within.is_none_or(|group| is_in(&ds, s, group))
                && (pattern.is_empty() || Name::found(&pattern, alias, &s.name, true))
        };
        ds.series.iter().filter(found).map(|s| s.id).collect()
    }
}

/// What a value is, and those within it, as `record_type()` of `host.py` reads it.
fn layout_json(layout: &Layout) -> Value {
    match &layout.kind {
        Kind::Record(fields) => {
            let field = |f: &tsmodel::records::Field| json!([f.name, f.at, layout_json(&f.of)]);
            let fields: Vec<Value> = fields.iter().map(field).collect();
            json!({"fields": fields, "size": layout.size})
        }
        Kind::Array(sizes, of) => json!({"array": sizes, "of": layout_json(of)}),
        Kind::Elsewhere(what) => json!({"elsewhere": what}),
        _ => json!(layout.numpy()),
    }
}

/// Values that are no numbers: what is said of them, and the arrays that `unpacked()` of `host.py`
/// makes them of again.
fn others(values: &Values) -> Option<(Value, Vec<Sent>)> {
    let n = values.len();
    let var = |of: &VarArray| {
        let ends = of.iter().scan(0, |end, one| {
            *end += one.len() as u64;
            Some(*end)
        });
        let ends = Sent::Other("<u8", n, ends.flat_map(u64::to_le_bytes).collect());
        let bytes: Vec<u8> = of.iter().flatten().copied().collect();
        vec![ends, Sent::Other("|u1", bytes.len(), bytes)]
    };
    let (mut what, mut arrays) = match &values.data {
        Data::Str(texts) => (json!({}), var(texts)),
        Data::Bytes(all) => (json!({}), var(all)),
        Data::Record(all) => {
            let bytes = all.as_bytes().to_vec();
            (
                json!({"layout": layout_json(all.layout())}),
                vec![Sent::Other("|u1", bytes.len(), bytes)],
            )
        }
        Data::C32(all) => {
            let bytes = all.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
            (json!({}), vec![Sent::Other("<c8", n, bytes)])
        }
        Data::C64(all) => {
            let bytes = all.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
            (json!({}), vec![Sent::Other("<c16", n, bytes)])
        }
        _ => return None,
    };
    what["type"] = json!(ValueKind::of(values.dtype()).name());
    what["gaps"] = json!(values.validity.is_some());
    if values.validity.is_some() {
        let there = (0..n).map(|i| u8::from(values.is_valid(i))).collect();
        arrays.push(Sent::Other("|b1", n, there));
    }
    Some((what, arrays))
}

/// The samples of a series: its values, and its time as it is kept.
fn samples(handle: &DatasetHandle, id: SeriesId) -> Result<Reply, String> {
    let said = |e: tsmodel::Error| e.to_string();
    let values = handle.series(id).map_err(said)?;
    let mut reply = Reply::default();
    if let Some(numbers) = F64s::of(&values) {
        reply.arrays.push(Sent::Numbers(numbers));
    } else {
        let (what, arrays) = others(&values).expect("what is no number is one of these");
        reply.header.insert("values".into(), what);
        reply.arrays = arrays;
    }
    match handle.time_of(id).map_err(said)? {
        TimeData::Uniform { start, step, .. } => {
            reply.header.insert("time".into(), json!({"start": start, "step": step}));
        }
        TimeData::Explicit(t) => reply.arrays.push(Sent::Numbers(t)),
    }
    Ok(reply)
}

/// What a script runs on.
pub struct Asked {
    pub handle: Arc<DatasetHandle>,
    /// None where it is a group or the file: what is in those is asked for by itself.
    pub source: Option<SeriesId>,
    /// What an analysis made of it, if one did.
    pub analysis: Option<Arc<Analysis>>,
    pub file: File,
    /// The series of the file it was made from in the end.
    pub root: Option<SeriesId>,
}

const NO_SOURCE: &str = "it is not of one series";

impl Asked {
    /// What the source and an analysis of it say besides what they say of a series.
    pub fn tell(analysis: &Analysis, told: &mut Map<String, Value>) {
        let mut put = |k: &str, v: Value| told.insert(k.to_owned(), v);
        let scale = |log: bool| json!(if log { "log" } else { "linear" });
        put("label", json!(analysis.label.original()));
        put("x_label", json!(analysis.x_label.original()));
        put("x_scale", scale(analysis.log[0]));
        put("y_scale", scale(analysis.log[1]));
        put(
            "kind",
            json!(match &analysis.shape {
                Shape::Line | Shape::Points => "line",
                Shape::Bins { .. } => "histogram",
                Shape::Grid { .. } => "heat map",
            }),
        );
        if let Shape::Grid { y_label, y_unit, .. } = &analysis.shape {
            put("y_label", json!(y_label.original()));
            put("y_unit", json!(unit_text(y_unit)));
        }
        // What a time is called where there is one.
        if let Some(unit) = told.remove("time_unit") {
            told.insert("x_unit".into(), unit);
        }
    }

    fn own_samples(&self) -> Result<Reply, String> {
        let mut reply = samples(&self.handle, self.source.ok_or(NO_SOURCE)?)?;
        match self.analysis.as_deref().map(|a| &a.shape) {
            Some(Shape::Bins { edges }) => {
                reply.arrays.truncate(1);
                reply.arrays.push(Sent::Numbers(edges.clone()));
            }
            Some(Shape::Grid { x, y, .. }) => {
                reply.arrays.truncate(1);
                reply.arrays.extend([x.clone(), y.clone()].map(Sent::Numbers));
            }
            Some(Shape::Line | Shape::Points) | None => {}
        }
        Ok(reply)
    }

    /// The series a question is of; None for the source.
    fn series(header: &Map<String, Value>) -> Option<SeriesId> {
        header.get("series").and_then(Value::as_u64).map(|n| SeriesId(n as u32))
    }
}

impl Viewer for Asked {
    fn answer(&mut self, ask: &str, header: &Map<String, Value>) -> Result<Reply, String> {
        match ask {
            "samples" => match Asked::series(header) {
                Some(id) => {
                    let name = self.file.handle.dataset().series(id).map(|s| s.name.clone());
                    let name = name.ok_or("there is no such series")?;
                    samples(&self.file.handle, id).map_err(|e| format!("{name}: {e}"))
                }
                None => self.own_samples(),
            },
            "about" if header.contains_key("of") => {
                let of = [("series".to_owned(), json!(self.root.ok_or(NO_SOURCE)?.0))];
                self.file.about(&of.into_iter().collect())
            }
            "about" => self.file.about(header),
            "file" => Ok(self.file.all()),
            "find" => {
                let pattern = header.get("pattern").and_then(Value::as_str).unwrap_or_default();
                let within = header.get("group").and_then(Value::as_u64);
                let found = self.file.find(pattern, within.map(|n| GroupId(n as u32)));
                let found: Vec<u32> = found.iter().map(|id| id.0).collect();
                let header = [("found".to_owned(), json!(found))].into_iter().collect();
                Ok(Reply { header, arrays: Vec::new() })
            }
            _ => Err(format!("the viewer does not know what {ask} is")),
        }
    }

    fn reads(&self, ask: &str, header: &Map<String, Value>) -> Option<String> {
        let (handle, id) = match Asked::series(header) {
            Some(id) => (&self.file.handle, id),
            None => (&self.handle, self.source?),
        };
        let there = ask != "samples" || handle.is_cached(id);
        (!there).then(|| handle.dataset().series(id).map(|s| s.name.clone())).flatten()
    }
}
