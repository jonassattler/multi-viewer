//! What scripts return, as the viewer keeps it: a time series, an analysis -- a line over
//! something other than time, a histogram, a heat map --, highlights or KPIs; each out of the answer
//! of `host.py`, which has checked it.
//!
//! All of them have a dataset of one series, so that whatever the app does with a series works
//! for them: its unit is that of the values, and its time base holds what they are over. Only the
//! series of highlights and of KPIs are empty.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use egui::Color32;
use serde_json::Value;
use tsmodel::{
    Confidence, DType, Data, Dataset, DatasetHandle, F64s, Origin, Quantity, SeriesId, SeriesInfo,
    TimeBase, TimeBaseId, TimeData, TimeKind, UcumStatus, Unit, Values,
};

use super::python::Message;
use super::{Failure, ScriptKind, Translations};
use crate::app::LineColour;
use crate::carbon;
use crate::i18n::Spoken;
use crate::tr;
use crate::units::{self, Measure};

/// What an analysis is drawn as.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A line, whose x may turn back.
    Line,
    /// The same samples with no line from one to the next.
    Points,
    /// A count between every two edges, of which there is one more.
    Bins { edges: F64s },
    /// A value at every x of every y, a row for each y.
    Grid { x: F64s, y: F64s, y_label: Spoken, y_unit: Unit },
}

/// What an analysis says of itself besides its values.
#[derive(Clone, Debug, PartialEq)]
pub struct Analysis {
    pub shape: Shape,
    /// What the values are, where the script says it.
    pub label: Spoken,
    pub x_label: Spoken,
    /// The axes that are logarithmic unless the user says otherwise.
    pub log: [bool; 2],
}

/// Where along an axis something is marked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Span {
    At(f64),
    From(f64, f64),
}

impl Span {
    pub fn middle(self) -> f64 {
        match self {
            Span::At(v) => v,
            Span::From(a, b) => a + (b - a) / 2.0,
        }
    }

    /// The same after `f`, which may turn it round.
    pub fn map(self, f: impl Fn(f64) -> f64) -> Span {
        match self {
            Span::At(v) => Span::At(f(v)),
            Span::From(a, b) => {
                let (a, b) = (f(a), f(b));
                Span::From(a.min(b), a.max(b))
            }
        }
    }

    fn from_json(value: &Value) -> Option<Span> {
        match value {
            Value::Array(ends) => Some(Span::From(ends.first()?.as_f64()?, ends.get(1)?.as_f64()?)),
            at => at.as_f64().map(Span::At),
        }
    }
}

/// A place worth looking at: a point where it has an x and a y, a line across the plot where it
/// has one of them, and a region where they are spans.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Highlight {
    pub x: Option<Span>,
    pub y: Option<Span>,
    pub label: Spoken,
    pub note: Spoken,
    /// What the script has it drawn in, if it says that: one of the highlights' colours, or one of
    /// its own.
    pub colour: Option<LineColour>,
}

impl Highlight {
    fn from_json(value: &Value, words: &Translations) -> Option<Highlight> {
        let text = |key: &str| {
            let text = value.get(key).and_then(Value::as_str).map(crate::text::quoted);
            text.map(|text| words.result(text)).unwrap_or_default()
        };
        let span = |key: &str| value.get(key).and_then(Span::from_json);
        let (x, y) = (span("x"), span("y"));
        x.or(y)?;
        Some(Highlight { x, y, label: text("label"), note: text("note"), colour: None })
    }
}

/// The places among the highlights' colours that numbers of a script stand for. One that is a place
/// has that, whatever the others are, so that it is the same colour in all that scripts make. Of the
/// others each has one that no other has, for as long as there are any.
fn places(numbers: BTreeSet<i64>) -> BTreeMap<i64, usize> {
    let n = carbon::MARKS;
    let own = |number: i64| usize::try_from(number).ok().filter(|place| *place < n);
    let mut taken = [false; carbon::MARKS];
    numbers.iter().filter_map(|number| own(*number)).for_each(|place| taken[place] = true);
    let place = |number: i64| {
        let place = own(number).unwrap_or_else(|| {
            let from = number.rem_euclid(n as i64) as usize;
            (from..from + n).map(|i| i % n).find(|i| !taken[*i]).unwrap_or(from)
        });
        taken[place] = true;
        (number, place)
    };
    numbers.into_iter().map(place).collect()
}

/// Highlights in the colours their script has given them.
fn coloured(given: &[Value], words: &Translations) -> Vec<Highlight> {
    let said = |h: &Value| h.get("color").cloned().unwrap_or_default();
    let places = places(given.iter().filter_map(|h| said(h).as_i64()).collect());
    let colour = |said: Value| match &said {
        Value::Number(number) => Some(LineColour::Mark(*places.get(&number.as_i64()?)?)),
        Value::String(name) => {
            let place = carbon::HIGHLIGHT_NAMES.iter().position(|n| n == name)?;
            Some(LineColour::Mark(place))
        }
        Value::Array(parts) => {
            let part = |i: usize| u8::try_from(parts.get(i)?.as_u64()?).ok();
            Some(LineColour::Custom(Color32::from_rgb(part(0)?, part(1)?, part(2)?)))
        }
        _ => None,
    };
    let one = |h| Some(Highlight { colour: colour(said(h)), ..Highlight::from_json(h, words)? });
    given.iter().filter_map(one).collect()
}

/// What highlights are drawn in where their script says it: each colour once, those of the viewer in
/// its order and then others as they come. None stands for the colour of the result, which those
/// have that it says nothing of. Nothing if it says nothing at all.
fn colours_of(all: &[Highlight]) -> Vec<Option<LineColour>> {
    if all.iter().all(|h| h.colour.is_none()) {
        return Vec::new();
    }
    let mut had = HashSet::new();
    let each = all.iter().map(|h| h.colour).filter(|colour| had.insert(*colour));
    let mut each: Vec<_> = each.collect();
    each.sort_by_key(|colour| match colour {
        None => 0,
        Some(LineColour::Place(place) | LineColour::Mark(place)) => 1 + place,
        Some(LineColour::Custom(_)) => usize::MAX,
    });
    each
}

/// A number with a name.
#[derive(Clone, Debug, PartialEq)]
pub struct Kpi {
    /// It is the same one in every table that has it in the original.
    pub name: Spoken,
    /// None where the script says that there is no value.
    pub value: Option<f64>,
    pub unit: Unit,
}

impl Kpi {
    fn from_json(value: &Value, source: &Source, words: &Translations) -> Option<Kpi> {
        let name = words.result(crate::text::quoted(value.get(0)?.as_str()?.trim()));
        let unit = source.unit_of(value.get(2).and_then(Value::as_str));
        Some(Kpi { name, value: value.get(1).and_then(Value::as_f64), unit })
    }
}

/// What a result is, besides its dataset.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Output {
    /// A time series, or nothing yet.
    #[default]
    Series,
    Analysis(Arc<Analysis>),
    /// And the colours that their script gives them, if it does.
    Highlights(Arc<[Highlight]>, Arc<[Option<LineColour>]>),
    Kpis(Arc<[Kpi]>),
}

/// A result.
pub struct Made {
    pub handle: Arc<DatasetHandle>,
    pub output: Output,
    /// What the script calls it.
    pub alias: Option<Spoken>,
}

// --- datasets ----------------------------------------------------------------------------------

/// What a result's dataset is before there is a result: `name` is the series'.
pub fn blank(origin: Origin, start_time_ns: Option<i64>, name: &str) -> Dataset {
    let mut ds = Dataset::new(Origin { format: "Post Processing".into(), ..origin });
    ds.start_time_ns = start_time_ns;
    let tb = ds.add_time_base(TimeBase::uniform(TimeBaseId(0), "", 0, 0.0, 1.0));
    ds.add_series(SeriesInfo::new(SeriesId(0), name, DType::F64, 0, tb));
    ds
}

/// The dataset of a result that is not there: its name, and no samples.
pub fn nothing(of: &Dataset) -> Dataset {
    let mut ds = of.clone();
    ds.series[0].len = 0;
    ds.time_bases[0] = TimeBase::uniform(TimeBaseId(0), "", 0, 0.0, 1.0);
    ds
}

/// A unit as a script is told it: in UCUM where it was understood, else as it was written.
pub fn unit_text(unit: &Unit) -> String {
    match unit.status {
        UcumStatus::Exact | UcumStatus::Mapped => unit.ucum.clone().unwrap_or_default(),
        _ => unit.raw.clone().unwrap_or_default(),
    }
}

/// The unit of a time base as a script is told it: seconds where it is a time and the file does
/// not say more, as the plots take it.
pub fn time_unit(tb: &TimeBase) -> String {
    match unit_text(&tb.unit) {
        unit if unit.is_empty() && tb.quantity == Quantity::Time => "s".to_owned(),
        unit => unit,
    }
}

/// How many seconds one of a unit of time is.
fn seconds(unit: &str) -> Option<f64> {
    let unit = Unit::from_raw(unit);
    if units::classify(&unit) != Some(Measure::Time) {
        return None;
    }
    units::base_factor(unit.ucum.as_deref()?)
}

/// What a script was run on, as far as its result depends on it. A group and a file have neither.
pub struct Source {
    /// The unit of its values, the one assigned to it by hand if there is one, and what they are
    /// over.
    pub unit: Unit,
    pub base: TimeBase,
}

impl Source {
    /// A unit a script returned: the source's as its file spells it, where it is that.
    fn unit_of(&self, text: Option<&str>) -> Unit {
        match text {
            Some(u) if u == unit_text(&self.unit) => self.unit.clone(),
            Some(u) if u == time_unit(&self.base) && !self.base.unit.is_none() => {
                self.base.unit.clone()
            }
            Some(u) if !u.trim().is_empty() => Unit::from_raw(u),
            _ => Unit::none(),
        }
    }
}

/// The result of a script out of its answer, in memory, with what the script has for the texts in it
/// in other languages. `time` reads the source's.
pub fn result(
    kind: ScriptKind,
    ds: Dataset,
    source: &Source,
    words: &Translations,
    time: impl FnOnce() -> Result<TimeData, Failure>,
    answer: Message,
) -> Result<Made, Failure> {
    let alias = answer.header.get("alias").and_then(Value::as_str);
    let alias = alias.map(|a| crate::text::quoted(a.trim())).filter(|a| !a.is_empty());
    let alias = alias.map(|alias| words.result(alias));
    let (handle, output) = match kind {
        ScriptKind::TimeSeries => (series(ds, source, time, answer)?, Output::Series),
        ScriptKind::Analysis => {
            let (handle, analysis) = analysis(ds, source, words, answer)?;
            (handle, Output::Analysis(Arc::new(analysis)))
        }
        ScriptKind::Highlight => {
            let given = answer.header.get("highlights").and_then(Value::as_array);
            let all = coloured(given.map_or(&[], Vec::as_slice), words);
            let colours = colours_of(&all).into();
            (keep(nothing(&ds), Vec::new(), None)?, Output::Highlights(all.into(), colours))
        }
        ScriptKind::Kpi => {
            let given = answer.header.get("kpis").and_then(Value::as_array);
            let given = given.into_iter().flatten();
            let all: Arc<[Kpi]> = given.filter_map(|k| Kpi::from_json(k, source, words)).collect();
            (keep(nothing(&ds), Vec::new(), None)?, Output::Kpis(all))
        }
    };
    Ok(Made { handle, output, alias })
}

/// A dataset of one series, with its values and, unless they are evenly spaced, its x.
fn keep(ds: Dataset, values: Vec<f64>, x: Option<F64s>) -> Result<Arc<DatasetHandle>, Failure> {
    DatasetHandle::in_memory(ds, vec![Values::from(Data::F64(values))], vec![x])
        .map_err(|e| Failure::new(e.to_string()))
}

fn series(
    mut ds: Dataset,
    source: &Source,
    time: impl FnOnce() -> Result<TimeData, Failure>,
    answer: Message,
) -> Result<Arc<DatasetHandle>, Failure> {
    let tb = &source.base;
    let text = |key: &str| answer.header.get(key).and_then(Value::as_str);
    let mut arrays = answer.arrays.into_iter();
    let values = arrays.next().ok_or_else(|| Failure::new(tr!("post-returned-nothing")))?;
    let len = values.len() as u64;
    // The unit the script was told is the source's, however the file spells it.
    let unit = match text("unit") {
        Some(u) if u != unit_text(&source.unit) => Unit::from_raw(u),
        _ => source.unit.clone(),
    };
    let mut new = TimeBase { id: TimeBaseId(0), len, source: 0, original: None, ..tb.clone() };
    let time = match arrays.next() {
        None => {
            new.note = Some(tr!("post-time-of-source").into());
            time()?
        }
        Some(mut times) => {
            new.name = "time".into();
            new.note = Some(tr!("post-time-of-script").into());
            new.kind = TimeKind::Source;
            if let Some(given) = text("time_unit").filter(|u| !u.trim().is_empty()) {
                let from = seconds(given).ok_or_else(|| {
                    Failure::new(tr!("post-time-unit", given = format!("{:?}", given)))
                })?;
                // In the unit of the source's time, so that the two line up; in seconds where
                // that is none.
                let to = if tb.quantity == Quantity::Time { time_unit(tb) } else { String::new() };
                let (to, unit) = match seconds(&to) {
                    Some(factor) => (factor, Unit::from_raw(&to)),
                    None => (1.0, Unit::from_raw("s")),
                };
                if from != to {
                    times.iter_mut().for_each(|t| *t = *t * from / to);
                }
                if tb.quantity != Quantity::Time {
                    (new.quantity, new.confidence) = (Quantity::Time, Confidence::Certain);
                }
                new.unit = unit;
            }
            TimeData::Explicit(F64s::from(times))
        }
    };
    let times = match &time {
        TimeData::Uniform { start, step, .. } => {
            new.kind = TimeKind::Uniform { start: *start, step: *step };
            None
        }
        TimeData::Explicit(t) => {
            new.kind = TimeKind::Source;
            Some(t.clone())
        }
    };
    ds.time_bases[0] = new;
    ds.series[0].len = len;
    ds.series[0].unit = unit;
    keep(ds, values, times)
}

/// What a unit says of what is along an axis.
fn quantity(unit: &Unit) -> Quantity {
    match units::classify(unit) {
        Some(Measure::Time) => Quantity::Time,
        Some(Measure::Angle) => Quantity::Angle,
        Some(Measure::Displacement) => Quantity::Distance,
        _ => Quantity::Other,
    }
}

fn analysis(
    mut ds: Dataset,
    source: &Source,
    words: &Translations,
    answer: Message,
) -> Result<(Arc<DatasetHandle>, Analysis), Failure> {
    let text = |key: &str| answer.header.get(key).and_then(Value::as_str);
    let label = |key: &str| -> Spoken {
        text(key).map(|text| words.result(crate::text::quoted(text))).unwrap_or_default()
    };
    let log = ["x_scale", "y_scale"].map(|key| text(key) == Some("log"));
    let mut arrays = answer.arrays.into_iter();
    let mut next = || arrays.next().ok_or_else(|| Failure::new(tr!("post-returned-little")));
    let values = next()?;
    let unit = source.unit_of(text("x_unit"));
    let mut base = TimeBase {
        name: label("x_label").to_string(),
        kind: TimeKind::Source,
        quantity: quantity(&unit),
        note: Some(tr!("post-time-of-script").into()),
        confidence: Confidence::Certain,
        unit,
        ..TimeBase::uniform(TimeBaseId(0), "", values.len() as u64, 0.0, 1.0)
    };
    let (shape, x) = match text("shape") {
        Some("histogram") => {
            let edges = next()?;
            let middles: Vec<f64> = edges.windows(2).map(|e| e[0] + (e[1] - e[0]) / 2.0).collect();
            (Shape::Bins { edges: F64s::from(edges) }, Some(middles))
        }
        Some("heat map") => {
            let (x, y) = (F64s::from(next()?), F64s::from(next()?));
            let (y_label, y_unit) = (label("y_label"), source.unit_of(text("y_unit")));
            // Its cells are not over anything one by one.
            base.kind = TimeKind::Uniform { start: 0.0, step: 1.0 };
            (Shape::Grid { x, y, y_label, y_unit }, None)
        }
        Some("points") => (Shape::Points, Some(next()?)),
        _ => (Shape::Line, Some(next()?)),
    };
    ds.time_bases[0] = base;
    ds.series[0].len = values.len() as u64;
    ds.series[0].unit = source.unit_of(text("unit"));
    let analysis = Analysis { shape, label: label("label"), x_label: label("x_label"), log };
    Ok((keep(ds, values, x.map(F64s::from))?, analysis))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn empty() -> Dataset {
        let origin = Origin {
            path: "x".into(),
            format: String::new(),
            format_version: None,
            size: 0,
            modified: None,
        };
        blank(origin, None, "speed › Twice")
    }

    /// The result of a script's answer for a series of three samples over `base`.
    fn made(
        kind: ScriptKind,
        base: TimeBase,
        arrays: Vec<Vec<f64>>,
        header: Value,
    ) -> Result<Made, Failure> {
        let source = Source { unit: Unit::from_raw("km/h"), base };
        let header = header.as_object().unwrap().clone();
        let time = || Ok(TimeData::Uniform { start: 1.0, step: 0.5, len: 3 });
        result(kind, empty(), &source, &Translations::default(), time, Message { header, arrays })
    }

    fn over_time(
        tb: TimeBase,
        arrays: Vec<Vec<f64>>,
        header: Value,
    ) -> Result<Arc<DatasetHandle>, Failure> {
        made(ScriptKind::TimeSeries, tb, arrays, header).map(|m| m.handle)
    }

    fn seconds_base(unit: &str) -> TimeBase {
        let mut tb = TimeBase::uniform(TimeBaseId(4), "t", 3, 1.0, 0.5);
        tb.unit = Unit::from_raw(unit);
        tb
    }

    #[test]
    fn a_result_without_a_time_has_its_source_s() {
        let h = over_time(seconds_base("s"), vec![vec![2.0, 4.0, 6.0]], json!({})).unwrap();
        let ds = h.dataset();
        assert_eq!(ds.validate(), Ok(()));
        assert_eq!(ds.series[0].name, "speed › Twice");
        assert_eq!(ds.series[0].unit, Unit::from_raw("km/h"));
        let time = h.time_of(SeriesId(0)).unwrap();
        assert_eq!(time, TimeData::Uniform { start: 1.0, step: 0.5, len: 3 });
        // The unit it was told comes back as the file spelt it, another one as it is.
        let h = over_time(seconds_base("s"), vec![vec![0.0; 3]], json!({"unit": "m/s2"})).unwrap();
        let unit = &h.dataset().series[0].unit;
        assert_eq!(units::classify(unit), Some(Measure::Acceleration));
    }

    #[test]
    fn a_time_of_its_own_is_in_the_unit_of_its_source_s() {
        let times = |source: &str, given: Value| -> Result<(Vec<f64>, String), Failure> {
            let arrays = vec![vec![1.0, 2.0], vec![0.0, 2000.0]];
            let h = over_time(seconds_base(source), arrays, given)?;
            let ds = h.dataset();
            assert_eq!(ds.validate(), Ok(()));
            Ok((h.time_of(SeriesId(0)).unwrap().to_vec(), ds.time_bases[0].unit.label().to_owned()))
        };
        let same = Ok((vec![0.0, 2000.0], "s".to_owned()));
        assert_eq!(times("s", json!({})), same);
        assert_eq!(times("s", json!({"time_unit": "s"})), same);
        assert_eq!(times("s", json!({"time_unit": "ms"})), Ok((vec![0.0, 2.0], "s".into())));
        assert_eq!(times("ms", json!({"time_unit": "ms"})), Ok((vec![0.0, 2000.0], "ms".into())));
        assert_eq!(times("ms", json!({"time_unit": "s"})), Ok((vec![0.0, 2e6], "ms".into())));
        for no_time in ["Hz", "m", "nonsense"] {
            let failed = times("s", json!({"time_unit": no_time})).unwrap_err();
            assert!(failed.text.contains("no unit of time"), "{no_time}: {failed:?}");
        }
    }

    #[test]
    fn a_script_can_give_a_time_to_a_series_without_one() {
        let index = TimeBase::index(TimeBaseId(0), "row", 3, "no time");
        assert_eq!(time_unit(&index), "");
        let arrays = || vec![vec![1.0, 2.0], vec![0.0, 0.1]];
        let h = over_time(index.clone(), arrays(), json!({"time_unit": "s"})).unwrap();
        let tb = h.dataset().time_bases[0].clone();
        assert_eq!((tb.quantity, tb.confidence), (Quantity::Time, Confidence::Certain));
        // Without a unit it is what it was: numbers of samples, still to be looked at.
        let h = over_time(index, arrays(), json!({})).unwrap();
        let tb = h.dataset().time_bases[0].clone();
        assert_eq!((tb.quantity, tb.confidence), (Quantity::Index, Confidence::Unknown));
    }

    #[test]
    fn an_analysis_is_a_series_over_what_the_script_says() {
        let said = json!({
            "shape": "line", "unit": "km/h", "x_unit": "Hz", "label": "Amplitude",
            "x_label": "Frequency", "x_scale": "log", "y_scale": "linear", "alias": " Mine ",
        });
        let arrays = vec![vec![1.0, 2.0, 3.0], vec![1.0, 10.0, 5.0]];
        let m = made(ScriptKind::Analysis, seconds_base("s"), arrays, said).unwrap();
        let ds = m.handle.dataset();
        assert_eq!((ds.validate(), m.alias.as_deref()), (Ok(()), Some("Mine")));
        assert_eq!(ds.series[0].unit, Unit::from_raw("km/h"));
        assert_eq!(
            (ds.time_bases[0].unit.label(), ds.time_bases[0].quantity),
            ("Hz", Quantity::Other)
        );
        assert_eq!(m.handle.time_of(SeriesId(0)).unwrap().to_vec(), [1.0, 10.0, 5.0]);
        let Output::Analysis(a) = &m.output else { panic!("{:?}", m.output) };
        assert_eq!((a.x_label.as_str(), a.log), ("Frequency", [true, false]));
        // Without a unit it has none: it is not the source's.
        let bare = json!({"shape": "histogram", "x_unit": "km/h"});
        let arrays = vec![vec![4.0, 6.0], vec![0.0, 10.0, 30.0]];
        let m = made(ScriptKind::Analysis, seconds_base("s"), arrays, bare).unwrap();
        let ds = m.handle.dataset();
        assert!(ds.series[0].unit.is_none());
        assert_eq!(ds.time_bases[0].unit, Unit::from_raw("km/h"));
        assert_eq!(m.handle.time_of(SeriesId(0)).unwrap().to_vec(), [5.0, 20.0]);
        // A heat map: as many values as it has cells.
        let map =
            json!({"shape": "heat map", "x_unit": "s", "y_unit": "Hz", "y_label": "Frequency"});
        let arrays = vec![vec![1.0; 6], vec![0.0, 1.0], vec![0.0, 5.0, 10.0]];
        let m = made(ScriptKind::Analysis, seconds_base("s"), arrays, map).unwrap();
        assert_eq!((m.handle.dataset().validate(), m.handle.dataset().series[0].len), (Ok(()), 6));
        let Output::Analysis(a) = &m.output else { panic!("{:?}", m.output) };
        let Shape::Grid { x, y, y_unit, .. } = &a.shape else { panic!("{a:?}") };
        assert_eq!((x.len(), y.len(), y_unit.label()), (2, 3, "Hz"));
    }

    #[test]
    fn highlights_are_points_lines_and_regions() {
        let said = json!({"highlights": [
            {"x": 1.5, "y": 2.0, "label": "Peak", "note": "the most"},
            {"y": 3}, {"x": [1, 2]}, {"label": "nowhere"},
        ]});
        let m = made(ScriptKind::Highlight, seconds_base("s"), Vec::new(), said).unwrap();
        assert_eq!(m.handle.dataset().validate(), Ok(()));
        let Output::Highlights(all, colours) = &m.output else { panic!("{:?}", m.output) };
        assert_eq!((all.len(), colours.len()), (3, 0));
        assert_eq!((all[0].x, all[0].y), (Some(Span::At(1.5)), Some(Span::At(2.0))));
        assert_eq!((all[1].x, all[1].y), (None, Some(Span::At(3.0))));
        assert_eq!(all[2].x, Some(Span::From(1.0, 2.0)));
        // Turned round, it is still from the less to the more.
        assert_eq!(Span::From(1.0, 2.0).map(|v| -v), Span::From(-2.0, -1.0));
        assert_eq!(Span::From(1.0, 2.0).middle(), 1.5);
    }

    #[test]
    fn highlights_have_the_colours_their_script_gives_them() {
        let made = |given: Value| {
            let one = |colour: &Value| json!({"x": 1.0, "color": colour});
            let all: Vec<Value> = given.as_array().unwrap().iter().map(one).collect();
            let said = json!({ "highlights": all });
            let m = made(ScriptKind::Highlight, seconds_base("s"), Vec::new(), said).unwrap();
            let Output::Highlights(all, colours) = m.output else { panic!("{:?}", m.output) };
            (all.iter().map(|h| h.colour).collect::<Vec<_>>(), colours.to_vec())
        };
        let mark = |place| Some(LineColour::Mark(place));
        let own = |r, g, b| Some(LineColour::Custom(Color32::from_rgb(r, g, b)));

        // The same number is the same colour, in whatever order they come; each is there once.
        let (all, each) = made(json!([3, 0, 3, null, 1]));
        assert_eq!(all, [mark(3), mark(0), mark(3), None, mark(1)]);
        assert_eq!(each, [None, mark(0), mark(1), mark(3)]);
        // A name is a colour of the same ones, and what is made of red, green and blue is itself.
        let names = carbon::HIGHLIGHT_NAMES;
        let (all, each) = made(json!([[1, 2, 3], names[19], [250, 0, 9], names[4], [1, 2, 3]]));
        assert_eq!(all, [own(1, 2, 3), mark(19), own(250, 0, 9), mark(4), own(1, 2, 3)]);
        assert_eq!(each, [mark(4), mark(19), own(1, 2, 3), own(250, 0, 9)]);
        // Numbers that are no places have one each that no other has, for as long as there are any.
        let (all, each) = made(json!([-1, 19, 20, 40, 0, 1000, -7000]));
        assert_eq!([all[1], all[4]], [mark(19), mark(0)]);
        assert_eq!(each.len(), 7, "{all:?}");
        let many: Vec<i64> = (100..100 + carbon::MARKS as i64).collect();
        assert_eq!(made(json!(many)).1.len(), carbon::MARKS);
        let (all, each) = made(json!((0..50).collect::<Vec<i64>>()));
        assert_eq!((all.len(), each.len()), (50, carbon::MARKS));
        assert_eq!(made(json!([i64::MIN, i64::MAX])).1.len(), 2);
    }
}
