//! Which dataset is the time of a series, and how its values become seconds.

use regex::Regex;
use tsmodel::meta::{days_from_civil, format_utc_ns};
use tsmodel::{timeguess, Confidence, Data, Dataset, SeriesId, Unit};

use super::{path_of, walk};

/// A series that may be the time of others.
pub struct Candidate {
    pub id: SeriesId,
    pub len: u64,
    pub probe: Probe,
}

/// What its name, its unit and its first value say of a dataset as a time.
pub struct Probe {
    /// 3 for one called what the user says a time is, 2 for one called "Time", 1 for one named
    /// like a time.
    pub score: u8,
    /// None where its unit is not one of time: its values are taken as they are.
    pub clock: Option<Clock>,
    basis: Basis,
    /// Whether its last value is after its first.
    rises: bool,
}

/// What the unit of a time was taken from.
#[derive(Clone, Debug, PartialEq)]
enum Basis {
    /// The file gives it.
    Unit(String),
    /// The file gives one that is not of time.
    Foreign(String),
    /// Seconds, as the file gives none.
    Assumed,
    /// The file gives none, but the values are what this many parts of a second since 1970
    /// come to nowadays.
    Size(&'static str),
    /// The values cannot be read.
    Unreadable(String),
}

/// Values as seconds: the count since the first, times the unit, after the start.
#[derive(Clone, Debug, PartialEq)]
pub struct Clock {
    unit: Step,
    /// The value counted from, where the times are absolute; 0 otherwise.
    zero: Zero,
    /// When that value was, in ns since 1970.
    pub start_ns: Option<i64>,
    /// How long that is after the start of the recording, in seconds.
    offset: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zero {
    Int(i64),
    Float(f64),
}

/// A unit as seconds: `num / den`, one of them 1, so that 3 ms become 0.003 and not a
/// neighbour of it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    num: f64,
    den: f64,
}

const SECOND: Step = Step { num: 1.0, den: 1.0 };

impl Step {
    fn of(unit: &str) -> Option<Step> {
        let (num, den) = match Unit::from_raw(unit).ucum.as_deref()? {
            "s" => (1.0, 1.0),
            "ms" => (1.0, 1e3),
            "us" => (1.0, 1e6),
            "ns" => (1.0, 1e9),
            "min" => (60.0, 1.0),
            "h" => (3600.0, 1.0),
            "d" => (86_400.0, 1.0),
            _ => return None,
        };
        Some(Step { num, den })
    }

    fn seconds(self, count: f64) -> f64 {
        count * self.num / self.den
    }
}

/// Seconds since 1970 between 2000 and 2100: a time of this size is a date, as nobody
/// records for thirty years.
const DATES: std::ops::Range<f64> = 946_684_800.0..4_102_444_800.0;

impl Clock {
    fn relative(unit: Step) -> Clock {
        Clock { unit, zero: Zero::Int(0), start_ns: None, offset: 0.0 }
    }

    /// Counted from `since`, in ns since 1970; the first value says when the recording began.
    fn absolute(unit: Step, first: Zero, since: i64) -> Clock {
        let per_count = unit.num * 1e9 / unit.den;
        let after = match first {
            Zero::Int(v) => i128::from(v) * per_count as i128,
            Zero::Float(v) => (v * per_count).round() as i128,
        };
        match i64::try_from(i128::from(since) + after) {
            Ok(ns) => Clock { unit, zero: first, start_ns: Some(ns), offset: 0.0 },
            Err(_) => Clock::relative(unit),
        }
    }

    /// Seconds after `start`, the start of the recording.
    pub fn after(mut self, start: Option<i64>) -> Clock {
        if let (Some(ns), Some(start)) = (self.start_ns, start) {
            self.offset = (ns - start) as f64 * 1e-9;
        }
        self
    }

    /// Whether the values are the seconds already.
    pub fn is_seconds(&self) -> bool {
        self.unit == SECOND && self.start_ns.is_none()
    }

    pub fn seconds(&self, values: &Data) -> Option<Vec<f64>> {
        let at = |count: f64| self.unit.seconds(count) + self.offset;
        let Zero::Int(zero) = self.zero else {
            let Zero::Float(zero) = self.zero else { unreachable!() };
            return Some(values.to_f64()?.into_iter().map(|v| at(v - zero)).collect());
        };
        Some(match values {
            // The difference is taken of the integers: ns since 1970 are more than an f64
            // can tell apart.
            Data::I64(v) if zero != 0 => {
                v.iter().map(|&v| at(v.wrapping_sub(zero) as f64)).collect()
            }
            Data::U64(v) if zero != 0 => {
                v.iter().map(|&v| at((v as i64).wrapping_sub(zero) as f64)).collect()
            }
            _ => values.to_f64()?.into_iter().map(|v| at(v - zero as f64)).collect(),
        })
    }
}

fn single(values: &Data) -> Option<Zero> {
    Some(match values {
        Data::I64(v) => Zero::Int(*v.first()?),
        Data::U64(v) => Zero::Int(i64::try_from(*v.first()?).ok()?),
        Data::F32(_) | Data::F64(_) => Zero::Float(values.get_f64(0)?),
        _ if !values.is_empty() => Zero::Int(values.get_f64(0)? as i64),
        _ => return None,
    })
}

impl Zero {
    fn as_f64(self) -> f64 {
        match self {
            Zero::Int(v) => v as f64,
            Zero::Float(v) => v,
        }
    }
}

/// A unit at the end of a name: `Time [ms]`, `t (s)`, `time_us`.
fn unit_in_name(name: &str) -> Option<&str> {
    let name = name.trim();
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some((_, unit)) = name.strip_suffix(close).and_then(|n| n.rsplit_once(open)) {
            return Some(unit);
        }
    }
    let (_, unit) = name.rsplit_once('_')?;
    matches!(unit, "s" | "sec" | "ms" | "us" | "ns").then_some(unit)
}

impl Probe {
    /// None where the name is not a time's, or the dataset cannot be one. Reads its first
    /// value and its last, each with `read`.
    pub fn of(
        name: &str,
        unit: Option<&str>,
        len: u64,
        own: Option<&Regex>,
        read: impl Fn(u64) -> tsmodel::Result<Data>,
    ) -> Option<Probe> {
        let known = if name.trim().eq_ignore_ascii_case("time") {
            2
        } else if timeguess::name_score(name) == 2 && name != "T" {
            // `T` is a temperature as likely as a time.
            1
        } else {
            0
        };
        let own = own.is_some_and(|own| own.is_match(name));
        if known == 0 && !own {
            return None;
        }
        let value = |i: u64| {
            let read = read(i).map_err(|e| e.to_string())?;
            single(&read).ok_or_else(|| "its values are out of range".to_owned())
        };
        let ends = match len {
            0 => None,
            _ => match value(0).and_then(|first| Ok((first, value(len - 1)?))) {
                Ok(ends) => Some(ends),
                Err(e) => {
                    let (basis, score) = (Basis::Unreadable(e), known.max(1));
                    return Some(Probe { score, clock: None, basis, rises: false });
                }
            },
        };
        let rises = len <= 1 || ends.is_some_and(|(first, last)| first.as_f64() < last.as_f64());
        let first = ends.map(|(first, _)| first).filter(|v| v.as_f64().is_finite());
        // What stays as it is counts something else.
        let date = first.filter(|_| rises);
        let (clock, basis) = clock_of(unit.or_else(|| unit_in_name(name)), first, date);
        // Whoever says that it is a time may know better than its unit, but a time does not go
        // back: then it is what its name makes it.
        let score = if own && rises { 3 } else { known };
        // Only the name speaks for one like that: what speaks against it decides.
        let refuted = !rises || clock.is_none();
        (score > 1 || (score == 1 && !refuted)).then_some(Probe { score, clock, basis, rises })
    }

    fn is_usable(&self) -> bool {
        !matches!(self.basis, Basis::Unreadable(_))
    }

    pub fn confidence(&self) -> Confidence {
        match (self.score, &self.basis) {
            (2 | 3, Basis::Unit(_) | Basis::Assumed) if self.rises => Confidence::Certain,
            _ => Confidence::Guessed,
        }
    }

    /// Why it was taken as the time, for the info panel.
    pub fn note(&self, path: &str) -> String {
        let mut note = match self.score {
            3 => format!(
                "\"{path}\" is called as your search terms have a time, has as many values and \
                 increases"
            ),
            2 => format!("\"{path}\" is called Time and has as many values"),
            _ => format!("\"{path}\" is named like a time, has as many values and increases"),
        };
        match &self.basis {
            Basis::Unit(unit) => note.push_str(&format!("; its unit is \"{unit}\"")),
            Basis::Foreign(unit) => {
                note.push_str(&format!("; but its unit, \"{unit}\", is not one of time"))
            }
            Basis::Assumed => note.push_str("; it has no unit and is taken to be in seconds"),
            Basis::Size(unit) => note.push_str(&format!(
                "; it has no unit, but values the size of {unit} since 1970, and is read as that"
            )),
            Basis::Unreadable(_) => {}
        }
        if !self.rises {
            note.push_str("; but it does not increase from its first value to its last");
        }
        if let Some(ns) = self.clock.as_ref().and_then(|c| c.start_ns) {
            note.push_str(&format!("; it begins on {}", format_utc_ns(ns)));
        }
        note
    }
}

/// `first` is the first value, `date` the same where it may be a date by its size.
fn clock_of(unit: Option<&str>, first: Option<Zero>, date: Option<Zero>) -> (Option<Clock>, Basis) {
    let is_date = |step: Step| date.filter(|f| DATES.contains(&step.seconds(f.as_f64())));
    let Some(unit) = unit else {
        let sizes = [(1.0, ""), (1e3, "milliseconds"), (1e6, "microseconds"), (1e9, "nanoseconds")];
        for (den, name) in sizes {
            let step = Step { num: 1.0, den };
            if let Some(first) = is_date(step) {
                let basis = if den == 1.0 { Basis::Assumed } else { Basis::Size(name) };
                return (Some(Clock::absolute(step, first, 0)), basis);
            }
        }
        return (Some(Clock::relative(SECOND)), Basis::Assumed);
    };
    let basis = Basis::Unit(unit.to_owned());
    // "days since 2020-01-01", as climate data has it.
    let lower = unit.to_lowercase();
    if let Some((step, since)) = lower.split_once(" since ") {
        return match (Step::of(step), instant(since), first) {
            (Some(step), Some(since), Some(first)) => {
                (Some(Clock::absolute(step, first, since)), basis)
            }
            (Some(step), ..) => (Some(Clock::relative(step)), basis),
            _ => (None, Basis::Foreign(unit.to_owned())),
        };
    }
    match Step::of(unit) {
        // Days that size are more likely a calendar's of their own.
        Some(step) if step.num == 1.0 => match is_date(step) {
            Some(first) => (Some(Clock::absolute(step, first, 0)), basis),
            None => (Some(Clock::relative(step)), basis),
        },
        Some(step) => (Some(Clock::relative(step)), basis),
        None => (None, Basis::Foreign(unit.to_owned())),
    }
}

/// "2020-01-31", "2020-1-31 12:30:00.5", "2020-01-31t12:30z", "… 12:30 +01:00", in ns since
/// 1970; UTC where it says nothing else.
fn instant(text: &str) -> Option<i64> {
    let text = text.trim().trim_end_matches("utc").trim_end_matches('z').trim_end();
    let (date, time) = text.split_once([' ', 't']).unwrap_or((text, ""));
    let mut ymd = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (ymd.next()??, ymd.next()??, ymd.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(0..=9999).contains(&y) {
        return None;
    }
    let time = time.trim();
    let (clock, zone) = match time.rfind(['+', '-']) {
        Some(i) => (time[..i].trim(), Some(&time[i..])),
        None => (time, None),
    };
    let hms = |text: &str| {
        let mut seconds = 0.0;
        for (part, size) in text.splitn(3, ':').zip([3600.0, 60.0, 1.0]) {
            let v = part.trim().parse::<f64>().ok().filter(|v| (0.0..=60.0).contains(v))?;
            seconds += v * size;
        }
        Some(seconds)
    };
    let mut seconds = if clock.is_empty() { 0.0 } else { hms(clock)? };
    if let Some(zone) = zone {
        let ahead = hms(&zone[1..])?;
        seconds += if zone.starts_with('-') { ahead } else { -ahead };
    }
    let days = days_from_civil(y, m as u32, d as u32);
    days.checked_mul(86_400_000_000_000)?.checked_add((seconds * 1e9).round() as i64)
}

/// The time of the series of `len` values in group `at`: one called "Time", or what the user says
/// a time is, with as many values, from that group up to the root, else one that is only named
/// like a time.
/// `probes` holds each group's, the best names first.
pub fn find<'a>(
    groups: &[walk::Group],
    probes: &'a [Vec<Candidate>],
    at: usize,
    len: u64,
) -> Option<&'a Candidate> {
    [2..=3, 1..=1].into_iter().find_map(|scores| {
        let above = std::iter::successors(Some(at), |&g| groups[g].parent);
        above.into_iter().find_map(|g| {
            probes[g]
                .iter()
                .find(|c| scores.contains(&c.probe.score) && c.len == len && c.probe.is_usable())
        })
    })
}

/// Why the series of `len` values in group `at` have no time, for the info panel.
pub fn none_found(
    ds: &Dataset,
    groups: &[walk::Group],
    probes: &[Vec<Candidate>],
    at: usize,
    len: u64,
) -> String {
    let mut note = format!(
        "no dataset called Time with {len} values in the group or above it: \
         the sample index stands in"
    );
    let nearest = std::iter::successors(Some(at), |&g| groups[g].parent)
        .flat_map(|g| &probes[g])
        .find(|c| c.probe.score >= 2);
    if let Some(c) = nearest {
        let path = path_of(ds, c.id);
        match &c.probe.basis {
            Basis::Unreadable(e) if c.len == len => {
                note.push_str(&format!(" (\"{path}\" cannot be read: {e})"))
            }
            _ => note.push_str(&format!(" (\"{path}\" has {})", c.len)),
        }
    }
    note
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400_000_000_000;

    fn clock_of(unit: Option<&str>, first: Option<Zero>) -> (Option<Clock>, Basis) {
        super::clock_of(unit, first, first)
    }

    #[test]
    fn instants_are_read() {
        assert_eq!(instant("1970-01-02"), Some(DAY));
        assert_eq!(instant("1970-1-2 0:0:0"), Some(DAY));
        assert_eq!(instant("1970-01-02t01:00:00.5z"), Some(DAY + 3_600_500_000_000));
        assert_eq!(instant("1970-01-02 01:00:00 +01:00"), Some(DAY));
        assert_eq!(instant("1970-01-02 01:00 -1:30"), Some(DAY + 9_000_000_000_000));
        assert_eq!(instant("1970-01-02 00:00:00 utc"), Some(DAY));
        for bad in ["", "yesterday", "1970-13-01", "1970-01-02 aa:00"] {
            assert_eq!(instant(bad), None, "{bad}");
        }
    }

    #[test]
    fn times_become_seconds() {
        let ms = clock_of(Some("ms"), Some(Zero::Float(0.0))).0.unwrap();
        assert!(!ms.is_seconds());
        assert_eq!(ms.seconds(&Data::F64(vec![0.0, 3.0, 7.0])).unwrap(), [0.0, 0.003, 0.007]);
        assert_eq!(ms.seconds(&Data::I32(vec![-1, 3])).unwrap(), [-0.001, 0.003]);
        let h = clock_of(Some("hours"), Some(Zero::Int(0))).0.unwrap();
        assert_eq!(h.seconds(&Data::U8(vec![0, 2])).unwrap(), [0.0, 7200.0]);
        assert!(clock_of(Some("s"), Some(Zero::Float(5.0))).0.unwrap().is_seconds());
        assert!(clock_of(None, None).0.unwrap().is_seconds());
        assert_eq!(clock_of(Some("V"), None), (None, Basis::Foreign("V".into())));
    }

    #[test]
    fn dates_count_from_the_start_of_the_recording() {
        // Nanoseconds since 1970 without a unit: more digits than an f64 has.
        let t0 = 1_700_000_000_000_000_000i64;
        let (clock, basis) = clock_of(None, Some(Zero::Int(t0)));
        assert_eq!(basis, Basis::Size("nanoseconds"));
        let clock = clock.unwrap();
        assert_eq!(clock.start_ns, Some(t0));
        let clock = clock.after(Some(t0 - 2_000_000_000));
        assert_eq!(clock.seconds(&Data::I64(vec![t0, t0 + 1])).unwrap(), [2.0, 2.0 + 1e-9]);
        assert_eq!(clock.seconds(&Data::U64(vec![t0 as u64])).unwrap(), [2.0]);

        let (clock, basis) = clock_of(Some("s"), Some(Zero::Float(1.7e9)));
        assert_eq!(basis, Basis::Unit("s".into()));
        let clock = clock.unwrap().after(Some(t0));
        assert_eq!(clock.seconds(&Data::F64(vec![1.7e9, 1.7e9 + 0.5])).unwrap(), [0.0, 0.5]);

        let since = clock_of(Some("days since 1970-01-02"), Some(Zero::Float(0.5))).0.unwrap();
        assert_eq!(since.start_ns, Some(DAY * 3 / 2));
        // Not a date: a day count of another calendar.
        assert_eq!(clock_of(Some("d"), Some(Zero::Float(45_000.0))).0.unwrap().start_ns, None);
    }

    #[test]
    fn units_are_found_in_names() {
        assert_eq!(unit_in_name("Time [ms]"), Some("ms"));
        assert_eq!(unit_in_name("t (s)"), Some("s"));
        assert_eq!(unit_in_name("time_us"), Some("us"));
        assert_eq!(unit_in_name("rel_time"), None);
        assert_eq!(unit_in_name("time"), None);
    }
}
