//! What the plots of an analysis are over: the names and units of their axes, what the units are
//! converted to, and which plots are over the same.

use std::collections::HashMap;
use std::sync::Arc;

use tsmodel::Unit;

use crate::app::App;
use crate::figure::unit_shown;
use crate::files::{FileId, SeriesKey};
use crate::i18n::Spoken;
use crate::post::{Analysis, ScriptKind, Shape};
use crate::units;

/// An axis of a plot as it is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Along {
    /// What it is of, `Frequency`, where the script says so.
    pub label: Spoken,
    pub unit: String,
    /// What the values the script gave are multiplied by to be in that.
    pub by: f64,
    /// It is the time of the recording: that of the other tabs, which is written as a clock and
    /// moves with a file that is put where it began.
    pub time: bool,
}

impl Along {
    /// What the axis is called: `Frequency [Hz]`.
    pub fn name(&self) -> String {
        named(&self.label, &self.unit)
    }

    /// Whether what is over one of them can be on the axis of the other.
    pub fn goes_with(&self, other: &Along) -> bool {
        self.quantity() == other.quantity()
    }

    /// What tells it from an axis of something else: its unit, or without one its name.
    pub fn quantity(&self) -> (bool, String) {
        let of = if self.unit.is_empty() {
            self.label.original().to_lowercase()
        } else {
            self.unit.clone()
        };
        (self.time, of)
    }
}

/// A name with its unit, either of which can be missing.
pub fn named(label: &str, unit: &str) -> String {
    match (label.is_empty(), unit.is_empty()) {
        (_, true) => label.to_owned(),
        (true, false) => unit.to_owned(),
        (false, false) => format!("{label} [{unit}]"),
    }
}

/// What a result is drawn as, and what its axes are multiplied by: all of an analysis that its
/// values do not say.
#[derive(Clone, Debug)]
pub(crate) struct Over {
    pub analysis: Arc<Analysis>,
    pub x: f64,
    /// Of a heat map's y.
    pub y: f64,
}

impl App {
    /// What an analysis made, if a series is one, and there is something.
    pub fn analysis_of(&self, key: SeriesKey) -> Option<&Arc<Analysis>> {
        self.result(key.file)?.analysis()
    }

    /// Whether a series is a heat map, which has the colours of a map and no line.
    pub fn is_grid(&self, key: SeriesKey) -> bool {
        self.analysis_of(key).is_some_and(|a| matches!(a.shape, Shape::Grid { .. }))
    }

    /// Whether a series is a line, whose samples can be marked and pointed at one by one.
    pub fn is_line(&self, key: SeriesKey) -> bool {
        self.analysis_of(key).is_none_or(|a| matches!(a.shape, Shape::Line | Shape::Points))
    }

    /// A unit as the Units menu has it shown, and what a value in it is multiplied by. The values
    /// of a series can be converted one by one; what they are over is as the menu says.
    pub(crate) fn unit_shown(&self, unit: &Unit) -> (Unit, f64) {
        let converted = || {
            let measure = units::classify(unit).filter(|m| m.is_menu())?;
            let prefs = self.settings.units.prefs(measure).filter(|p| p.auto)?;
            let factor = units::convert_factor(unit.ucum.as_deref()?, &prefs.pick)?;
            Some((units::unit_for(&prefs.pick), factor))
        };
        converted().unwrap_or_else(|| (unit.clone(), 1.0))
    }

    fn unit_along(&self, unit: &Unit) -> (String, f64) {
        let (unit, by) = self.unit_shown(unit);
        (units::shown(unit.label()), by)
    }

    /// The x axis of a series in the Analysis tab.
    pub fn x_axis(&self, key: SeriesKey) -> Along {
        if self.kind_of(key) != ScriptKind::Analysis {
            return Along {
                label: Spoken::ours("info-time"),
                unit: "s".into(),
                by: 1.0,
                time: true,
            };
        }
        let base = self.info(key).and_then(|s| self.dataset(key.file)?.time_base(s.time_base));
        let label = self.analysis_of(key).map(|a| a.x_label.clone()).unwrap_or_default();
        let Some(base) = base else {
            return Along { label, unit: String::new(), by: 1.0, time: false };
        };
        let (unit, by) = self.unit_along(&base.unit);
        let time = unit == "s" && label.original().eq_ignore_ascii_case("time");
        Along { label, unit, by, time }
    }

    /// Its y axis: what its values are, or what a heat map has them over.
    pub fn y_axis(&self, key: SeriesKey) -> Along {
        match self.analysis_of(key).map(|a| &a.shape) {
            Some(Shape::Grid { y_label, y_unit, .. }) => {
                let (unit, by) = self.unit_along(y_unit);
                Along { label: y_label.clone(), unit, by, time: false }
            }
            _ => self.value_axis(key),
        }
    }

    /// What its values are, whether that is along an axis or in the colours of a heat map.
    pub fn value_axis(&self, key: SeriesKey) -> Along {
        let label = self.analysis_of(key).map(|a| a.label.clone()).unwrap_or_default();
        let by = self.conversion(key).map_or(1.0, |c| c.factor);
        Along { label, unit: unit_shown(self, key), by, time: false }
    }

    /// The same as what a figure's lines are made of it.
    pub(crate) fn over(&self, key: SeriesKey) -> Option<Over> {
        let analysis = self.analysis_of(key)?.clone();
        Some(Over { analysis, x: self.x_axis(key).by, y: self.y_axis(key).by })
    }

    /// Which axes of a series are logarithmic if nobody says otherwise: those its script says are.
    pub fn log_of(&self, key: SeriesKey) -> [bool; 2] {
        self.analysis_of(key).map_or([false; 2], |a| a.log)
    }

    /// How what a series is over is that of the plots: what is added to it. What an analysis is
    /// over has nothing to do with when its file was recorded, unless that is the time.
    pub(crate) fn time_shift(&self, key: SeriesKey, offsets: &HashMap<FileId, f64>) -> f64 {
        let own = self.transform(key).shift;
        own + match self.result(key.file) {
            Some(d) if d.kind == ScriptKind::Analysis => match d.source.series() {
                Some(source) if self.x_axis(key).time => self.time_shift(source, offsets),
                _ => 0.0,
            },
            _ => offsets.get(&key.file).copied().unwrap_or(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_axis_is_named_and_goes_with_those_of_the_same() {
        let along = |label: &str, unit: &str, time| Along {
            label: label.into(),
            unit: unit.into(),
            by: 1.0,
            time,
        };
        let names = [("Frequency", "Hz"), ("", "Hz"), ("Order", ""), ("", "")];
        let names = names.map(|(label, unit)| along(label, unit, false).name());
        assert_eq!(names, ["Frequency [Hz]", "Hz", "Order", ""]);
        let (time, lag) = (along("Time", "s", true), along("Lag", "s", false));
        assert!(!time.goes_with(&lag), "a lag is no time of the recording");
        assert!(along("Speed", "km/h", false).goes_with(&along("Wheel Speed", "km/h", false)));
        assert!(!along("Speed", "km/h", false).goes_with(&along("Speed", "m/s", false)));
        assert!(along("Order", "", false).goes_with(&along("order", "", false)));
        assert!(!along("Order", "", false).goes_with(&along("Gear", "", false)));
    }
}
