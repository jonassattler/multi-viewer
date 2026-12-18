//! Which channels of a file are likely its position, by what they are called and the unit they
//! are in: what the dialog has picked already when it opens, and what its lists begin with. It
//! is a guess, and nothing is done with it until the user has seen it.

use std::collections::HashMap;

use tsmodel::{Dataset, SeriesId, SeriesInfo, TimeBaseId, Unit};

use super::{to_degrees, to_metres, Channels, Kind};
use crate::units;

/// The words for a latitude and for a longitude, in lower case.
const LATITUDE: &[&str] = &["lat", "latitude", "breite", "breitengrad", "geobreite"];
const LONGITUDE: &[&str] =
    &["lon", "long", "lng", "longitude", "länge", "laenge", "längengrad", "laengengrad"];
/// For what comes after the point of such a one.
const REST: &[&str] =
    &["frac", "fraction", "fractional", "dec", "decimal", "decimals", "rest", "remainder"];
/// For what comes before it.
const WHOLE: &[&str] = &["deg", "degree", "degrees", "int", "integer", "whole", "grad"];
/// What a displacement is called besides x or y.
const PLACE: &[&str] = &[
    "pos",
    "position",
    "disp",
    "displacement",
    "dist",
    "distance",
    "coord",
    "coordinate",
    "loc",
    "location",
    "path",
    "track",
    "local",
    "weg",
];
/// What is measured of a thing that has a direction, other than where it is.
const OTHER: &[&str] = &[
    "acc",
    "accel",
    "acceleration",
    "speed",
    "velocity",
    "vel",
    "v",
    "a",
    "g",
    "force",
    "torque",
    "moment",
    "rate",
    "gyro",
    "angle",
    "err",
    "error",
    "std",
    "dev",
    "accuracy",
    "sigma",
    "var",
    "variance",
    "cov",
    "jerk",
    "slip",
    "dir",
    "direction",
    "valid",
    "status",
    "quality",
];

/// The words of a name: apart are what is between letters and digits, and a capital after a small
/// letter.
fn words(name: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut from, mut last) = (None, ' ');
    for (i, c) in name.char_indices() {
        let begins = !last.is_alphanumeric()
            || (c.is_uppercase() && last.is_lowercase())
            || c.is_ascii_digit() != last.is_ascii_digit();
        if begins || !c.is_alphanumeric() {
            out.extend(from.take().map(|from| &name[from..i]));
        }
        if begins && c.is_alphanumeric() {
            from = Some(i);
        }
        last = c;
    }
    out.extend(from.map(|from| &name[from..]));
    out
}

/// Whether a word is one of these, which are in lower case, however it is written.
fn is(word: &str, of: &[&str]) -> bool {
    let same = |w: &&str| {
        // As long in either case, and most are told apart by that.
        w.len() == word.len() && word.chars().flat_map(char::to_lowercase).eq(w.chars())
    };
    of.iter().any(same)
}

fn any(words: &[&str], of: &[&str]) -> bool {
    words.iter().any(|w| is(w, of))
}

/// Which part of a degree a channel has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Whole,
    Rest,
    Either,
}

/// What a unit says of a channel that may be a coordinate: that it is one, that it is something
/// else, or nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Says {
    Yes,
    No,
    Nothing,
}

/// Whether a channel may be a coordinate at all.
pub fn possible(s: &SeriesInfo) -> bool {
    s.dtype.is_numeric() && !s.is_master && s.len > 0
}

/// What channels are likely to be of a position of one kind. There may be hundreds of thousands
/// of them, in a few units: what each unit says is found out once.
pub struct Likely {
    kind: Kind,
    units: HashMap<String, Says>,
}

impl Likely {
    pub fn new(kind: Kind) -> Likely {
        Likely { kind, units: HashMap::new() }
    }

    fn says(&mut self, unit: &Unit) -> Says {
        let Some(code) = unit.ucum.as_deref().filter(|_| !units::says_nothing(unit)) else {
            return Says::Nothing;
        };
        if let Some(says) = self.units.get(code) {
            return *says;
        }
        let factor = match self.kind {
            Kind::LatLon => to_degrees(unit),
            Kind::Plane => to_metres(unit),
        };
        let says = match factor {
            Ok(Some(_)) => Says::Yes,
            Ok(None) => Says::Nothing,
            Err(_) => Says::No,
        };
        self.units.insert(code.to_owned(), says);
        says
    }

    /// Which part of a longitude (`axis` 0) or a latitude a channel seems to be, or of an x or a
    /// y, and how little is sure of that, if it is of one.
    fn part(&mut self, words: &[&str], unit: &Unit, axis: usize) -> Option<(Part, u8)> {
        if !any(words, self.named(axis)) || any(words, OTHER) {
            return None;
        }
        let says = self.says(unit);
        if says == Says::No {
            return None;
        }
        if self.kind == Kind::LatLon {
            let part = match (any(words, REST), any(words, WHOLE)) {
                (true, false) => Part::Rest,
                (false, true) => Part::Whole,
                _ => Part::Either,
            };
            return Some((part, 0));
        }
        let place = any(words, PLACE) || words.len() == 1;
        match (place, says == Says::Yes) {
            (true, true) => Some((Part::Either, 0)),
            (true, false) | (false, true) => Some((Part::Either, 1)),
            (false, false) => None,
        }
    }

    /// The words for one of the axes.
    fn named(&self, axis: usize) -> &'static [&'static str] {
        match (self.kind, axis) {
            (Kind::LatLon, 0) => LONGITUDE,
            (Kind::LatLon, _) => LATITUDE,
            (Kind::Plane, 0) => &["x"],
            (Kind::Plane, _) => &["y"],
        }
    }

    /// How far down a channel is in the list of what an x (`axis` 0) or a y is picked from.
    /// `added` is for what is added to one that is picked already.
    pub fn rank(&mut self, name: &str, unit: &Unit, axis: usize, added: bool) -> u8 {
        match self.part(&words(name), unit, axis) {
            Some((Part::Rest, _)) => u8::from(!added),
            Some((_, sure)) if self.kind == Kind::Plane => sure,
            Some(_) => u8::from(added),
            None if self.says(unit) == Says::Yes => 2,
            None => 3,
        }
    }
}

/// A channel that seems to be of a position.
struct Found {
    id: SeriesId,
    time: TimeBaseId,
    part: Part,
    sure: u8,
    /// Its name without the word for the axis, and without those for a part of a degree too:
    /// that of the channel it goes with.
    with_parts: Vec<String>,
    without: Vec<String>,
}

/// The channels that seem to be where a file was, for one of its times: those with that time
/// before others. `unit` is the unit of each, as it may have been assigned.
pub fn guess(
    ds: &Dataset,
    time: TimeBaseId,
    kind: Kind,
    unit: impl Fn(&SeriesInfo) -> Unit,
) -> Option<Channels> {
    let mut likely = Likely::new(kind);
    let mut found: [Vec<Found>; 2] = Default::default();
    for s in ds.series.iter().filter(|s| possible(s)) {
        let words = words(&s.name);
        for (axis, found) in found.iter_mut().enumerate() {
            let named = likely.named(axis);
            // Most have no word for it in them.
            if !any(&words, named) {
                continue;
            }
            let Some((part, sure)) = likely.part(&words, &unit(s), axis) else { continue };
            let left = |drop: &[&[&str]]| -> Vec<String> {
                let stays = |w: &&&str| !drop.iter().any(|d| is(w, d));
                words.iter().filter(stays).map(|w| w.to_lowercase()).collect()
            };
            found.push(Found {
                id: s.id,
                time: s.time_base,
                part,
                sure,
                with_parts: left(&[named]),
                without: left(&[named, REST, WHOLE]),
            });
        }
    }
    // Those of one time that are called the same but for the axis go together.
    let [xs, ys] = &found;
    let of_name = |all: &'_ [Found], rest: bool| {
        let mut out: HashMap<(TimeBaseId, Vec<String>), Vec<usize>> = HashMap::new();
        for (i, f) in all.iter().enumerate().filter(|(_, f)| (f.part == Part::Rest) == rest) {
            let same = out.entry((f.time, f.without.clone())).or_default();
            // Of more than a few of one name none is more likely than another.
            if same.len() < 8 {
                same.push(i);
            }
        }
        out
    };
    let (with, rests) = (of_name(xs, false), [of_name(xs, true), of_name(ys, true)]);
    let mut best: Option<(u32, Channels)> = None;
    for y in ys.iter().filter(|y| y.part != Part::Rest) {
        let name = (y.time, y.without.clone());
        let Some(x) = with.get(&name).and_then(|same| {
            let same = same.iter().map(|&i| &xs[i]);
            same.min_by_key(|x| (x.part != y.part, x.with_parts != y.with_parts))
        }) else {
            continue;
        };
        let cost = u32::from(y.time != time) * 100
            + u32::from(x.sure + y.sure) * 10
            + y.without.len() as u32;
        if best.as_ref().is_some_and(|(least, _)| *least <= cost) {
            continue;
        }
        let [more_x, more_y] = [(&rests[0], xs), (&rests[1], ys)]
            .map(|(rests, all)| rests.get(&name).and_then(|r| r.first()).map(|&i| all[i].id));
        let channels = match (more_x, more_y) {
            // Both or none: one that is in two parts beside one that is whole is something else.
            (Some(rx), Some(ry)) => Channels { kind, x: vec![x.id, rx], y: vec![y.id, ry] },
            _ => Channels { kind, x: vec![x.id], y: vec![y.id] },
        };
        best = Some((cost, channels));
    }
    best.map(|(_, channels)| channels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsmodel::{DType, Origin, TimeBase};

    /// A dataset of channels, each a name, a unit and which time it has.
    fn dataset(channels: &[(&str, &str, u32)]) -> Dataset {
        let mut ds = Dataset::new(Origin::from_path("x", "MDF"));
        let times = channels.iter().map(|c| c.2).max().unwrap_or(0) + 1;
        for t in 0..times {
            ds.add_time_base(TimeBase::uniform(TimeBaseId(t), "time", 10, 0.0, 1.0));
        }
        for (name, unit, time) in channels {
            let mut s = SeriesInfo::new(SeriesId(0), name, DType::F64, 10, TimeBaseId(*time));
            s.unit = if unit.is_empty() { Unit::none() } else { Unit::from_raw(unit) };
            ds.add_series(s);
        }
        ds
    }

    fn names(ds: &Dataset, time: u32, kind: Kind) -> Option<[String; 2]> {
        let c = guess(ds, TimeBaseId(time), kind, |s| s.unit.clone())?;
        let name = |ids: &[SeriesId]| {
            let names: Vec<&str> =
                ids.iter().map(|&id| ds.series(id).unwrap().name.as_str()).collect();
            names.join("+")
        };
        Some([name(&c.x), name(&c.y)])
    }

    fn guessed(channels: &[(&str, &str, u32)], kind: Kind) -> Option<[String; 2]> {
        names(&dataset(channels), 0, kind)
    }

    fn pair(x: &str, y: &str) -> Option<[String; 2]> {
        Some([x.to_owned(), y.to_owned()])
    }

    #[test]
    fn names_are_taken_apart() {
        assert_eq!(words("GPS_Latitude"), ["GPS", "Latitude"]);
        assert_eq!(words("PosX"), ["Pos", "X"]);
        assert_eq!(words("_Länge2 "), ["Länge", "2"]);
        assert_eq!(words(""), [""; 0]);
        assert!(is("LÄNGE", LONGITUDE) && is("Lon", LONGITUDE) && !is("Lone", LONGITUDE));
        assert_eq!(words("lateral_acc"), ["lateral", "acc"]);
        assert_eq!(words("gps2.lon [deg]"), ["gps", "2", "lon", "deg"]);
        assert_eq!(words("GPSLat"), ["GPSLat"]);
    }

    #[test]
    fn a_latitude_is_told_from_what_is_lateral() {
        let found = guessed(
            &[
                ("Lat_Acceleration", "m/s²", 0),
                ("Long_Acceleration", "", 0),
                ("GPS_Latitude", "deg", 1),
                ("GPS_Longitude", "deg", 1),
            ],
            Kind::LatLon,
        );
        assert_eq!(found, pair("GPS_Longitude", "GPS_Latitude"));
        assert_eq!(guessed(&[("lateral_acc", "", 0), ("speed", "", 0)], Kind::LatLon), None);
        assert_eq!(guessed(&[("lat", "", 0)], Kind::LatLon), None, "nothing to go with it");
    }

    #[test]
    fn whole_degrees_go_with_the_rest_of_them() {
        let found = guessed(
            &[
                ("Latitude_Degrees", "deg", 0),
                ("Latitude_Decimals", "deg", 0),
                ("Longitude_Degrees", "deg", 0),
                ("Longitude_Decimals", "deg", 0),
            ],
            Kind::LatLon,
        );
        let x = "Longitude_Degrees+Longitude_Decimals";
        assert_eq!(found, pair(x, "Latitude_Degrees+Latitude_Decimals"));
        // In degrees, and all of them.
        let found = guessed(&[("lat_deg", "", 0), ("lon_deg", "", 0)], Kind::LatLon);
        assert_eq!(found, pair("lon_deg", "lat_deg"));
    }

    #[test]
    fn those_of_the_same_time_come_first() {
        let ds =
            dataset(&[("lat", "", 0), ("lon", "", 0), ("latitude", "", 1), ("longitude", "", 1)]);
        assert_eq!(names(&ds, 0, Kind::LatLon), pair("lon", "lat"));
        assert_eq!(names(&ds, 1, Kind::LatLon), pair("longitude", "latitude"));
        // One of each time is no pair.
        assert_eq!(guessed(&[("lat", "", 0), ("lon", "", 1)], Kind::LatLon), None);
    }

    #[test]
    fn an_x_goes_with_the_y_of_its_name() {
        let found = guessed(
            &[
                ("Force_X", "kN", 0),
                ("Force_Y", "kN", 0),
                ("Acc_X", "", 0),
                ("Acc_Y", "", 0),
                ("Pos_X", "m", 0),
                ("Pos_Y", "mm", 0),
            ],
            Kind::Plane,
        );
        assert_eq!(found, pair("Pos_X", "Pos_Y"));
        assert_eq!(guessed(&[("x", "", 0), ("y", "", 0)], Kind::Plane), pair("x", "y"));
        assert_eq!(guessed(&[("Front_X", "", 0), ("Front_Y", "", 0)], Kind::Plane), None);
        assert_eq!(guessed(&[("Pos_X", "m", 0), ("Disp_Y", "m", 0)], Kind::Plane), None);
    }

    #[test]
    fn what_is_likely_is_listed_first() {
        let deg = Unit::from_raw("deg");
        let mut likely = Likely::new(Kind::LatLon);
        let mut rank = |name, unit: &Unit, axis, added| likely.rank(name, unit, axis, added);
        assert_eq!(rank("Latitude", &deg, 1, false), 0);
        assert_eq!(rank("lat_frac", &deg, 1, false), 1);
        assert_eq!(rank("lat_frac", &deg, 1, true), 0);
        assert_eq!(rank("Latitude", &deg, 0, false), 2);
        assert_eq!(rank("Speed", &Unit::from_raw("km/h"), 1, false), 3);
    }
}
