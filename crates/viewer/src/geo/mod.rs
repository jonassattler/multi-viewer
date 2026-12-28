//! Where series were recorded. A file gives values and the times of them; here it is said which
//! of its channels say where that was, and from the time of a value follows its place.
//!
//! A position belongs to a time and not to a series: those that share a time share it. It is
//! given by channels of the same file -- a latitude and a longitude, or an x and a y, each of
//! them one channel or the sum of some -- and it is all the same whether those have the same
//! times as the series or others: between two positions it is on the line from one to the other.
//! So one answer does for all times of a file, and [`App::set_position`] gives it to all that
//! have none.
//!
//! The way through the positions of the same channels of a file is a path ([`PathKey`]), however
//! many times and series are on it: it has one line on the map, one slider and one colour. Paths
//! are made on another thread, of what is plotted alone, and only once the map is looked at.
//!
//! Distances between degrees are those on the globe, from each position to the next, and the map
//! of them is the one every map on the web is ([`earth`]), with a map that the user has under it
//! ([`maps`]). An x and a y are on a plane.

mod aside;
pub mod bands;
pub mod dialog;
pub mod earth;
pub mod guess;
pub mod highlights;
mod labels;
mod line;
pub mod map;
pub mod maps;
pub mod path_menu;
pub mod picture;
pub mod rose;
mod route;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::Color32;
use tsmodel::{held, DatasetHandle, F64s, SeriesId, TimeBase, TimeBaseId, Track, Unit};

use crate::app::{App, LineColour};
use crate::carbon;
use crate::colourmap::{ColourMap, Scheme};
use crate::files::{FileId, Jobs, Msg, SeriesKey};
use crate::i18n;
use crate::names::Name;
use crate::post;
use crate::tab::Tab;
use crate::text;
use crate::tr;
use crate::units::{self, Measure};

/// What a position is given in. The two are not on one map: nothing says where on the Earth an x
/// and a y are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Degrees: x is the longitude, y the latitude.
    LatLon,
    /// A distance from somewhere, in x and in y.
    Plane,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::LatLon, Kind::Plane];

    /// What its map is called.
    pub fn label(self) -> &'static str {
        match self {
            Kind::LatLon => "Lat/Lon",
            Kind::Plane => "X/Y",
        }
    }

    /// What its x and its y are called.
    pub fn axes(self) -> [&'static str; 2] {
        match self {
            Kind::LatLon => [tr!("map-longitude"), tr!("map-latitude")],
            Kind::Plane => ["X", "Y"],
        }
    }
}

/// The channels that say where something was: those of x, and those of y. The values of several
/// are added up -- whole degrees in one, the rest of them in another.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Channels {
    pub kind: Kind,
    pub x: Vec<SeriesId>,
    pub y: Vec<SeriesId>,
}

/// A path: the channels of a file it goes by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PathKey {
    pub file: FileId,
    pub channels: Arc<Channels>,
}

/// The positions set for the times of a file.
#[derive(Clone, Default, PartialEq)]
struct OfFile {
    /// That of every time that has none of its own; those that come later, of signals decoded
    /// from its frames, have it too.
    usual: Option<Arc<Channels>>,
    own: HashMap<TimeBaseId, Option<Arc<Channels>>>,
}

impl OfFile {
    fn of(&self, time: TimeBaseId) -> Option<&Arc<Channels>> {
        match self.own.get(&time) {
            Some(own) => own.as_ref(),
            None => self.usual.as_ref(),
        }
    }
}

/// What a path was made of besides the samples: when it differs, it is made again.
#[derive(Clone, Debug, PartialEq)]
struct MadeOf {
    /// What the values of each channel are multiplied by, x and y.
    factors: [Vec<f64>; 2],
    /// Whether x and y are in metres after that, rather than in nobody says what.
    metres: bool,
    times: Vec<TimeBase>,
}

/// A path, or why there is none.
#[derive(Clone)]
pub enum PathState {
    Loading,
    Ready(Arc<Track>),
    Failed(String),
}

struct Path {
    of: Result<MadeOf, String>,
    stamp: u64,
    state: PathState,
}

#[derive(Default)]
pub struct Geo {
    positions: HashMap<FileId, OfFile>,
    paths: HashMap<PathKey, Path>,
    /// The paths of what is plotted and of what is on the map, in the order of the plots.
    shown: Vec<PathKey>,
    /// Each path's place among the colours, kept so that it keeps its colour; and that of those
    /// that were given one that is none of these.
    colours: HashMap<PathKey, usize>,
    custom: HashMap<PathKey, Color32>,
    /// The series on the map, beside their paths, in the order they came there.
    on_map: Vec<SeriesKey>,
    next_stamp: u64,
    /// What is being picked for a time, in the Issues and on the map.
    pub edits: HashMap<(FileId, TimeBaseId), dialog::Edit>,
    /// Where the dialogs drew their widgets last frame, for the tests.
    pub last: dialog::Drawn,
}

/// What was said of where files were and of what is on the map, to have it so again.
#[derive(Clone, Default)]
pub(crate) struct Remembered {
    positions: HashMap<FileId, OfFile>,
    on_map: Vec<SeriesKey>,
    colours: HashMap<PathKey, usize>,
    custom: HashMap<PathKey, Color32>,
}

impl Remembered {
    /// The files that any of it is of.
    pub(crate) fn files(&self) -> impl Iterator<Item = FileId> + '_ {
        let paths = self.colours.keys().chain(self.custom.keys()).map(|path| path.file);
        self.positions.keys().copied().chain(self.on_map.iter().map(|key| key.file)).chain(paths)
    }

    /// Whether the user would see no difference. The colours that paths were given by themselves
    /// are none.
    pub(crate) fn same(&self, other: &Remembered) -> bool {
        self.positions == other.positions
            && self.on_map == other.on_map
            && self.custom == other.custom
    }
}

impl Geo {
    pub(crate) fn remember(&self) -> Remembered {
        Remembered {
            positions: self.positions.clone(),
            on_map: self.on_map.clone(),
            colours: self.colours.clone(),
            custom: self.custom.clone(),
        }
    }

    pub(crate) fn restore(&mut self, was: &Remembered) {
        let Remembered { positions, on_map, colours, custom } = was.clone();
        (self.positions, self.on_map) = (positions, on_map);
        (self.colours, self.custom) = (colours, custom);
        self.edits.clear();
    }

    /// The paths of what is plotted.
    pub fn shown(&self) -> &[PathKey] {
        &self.shown
    }

    pub fn state(&self, path: &PathKey) -> Option<&PathState> {
        self.paths.get(path).map(|p| &p.state)
    }

    pub fn track(&self, path: &PathKey) -> Option<&Arc<Track>> {
        match self.state(path) {
            Some(PathState::Ready(track)) => Some(track),
            _ => None,
        }
    }

    /// Whether the distances along a path are in metres.
    pub fn in_metres(&self, path: &PathKey) -> bool {
        self.paths.get(path).is_some_and(|p| p.of.as_ref().is_ok_and(|of| of.metres))
    }

    /// Whether any path is still being made.
    pub fn loading(&self) -> bool {
        self.paths.values().any(|p| matches!(p.state, PathState::Loading))
    }

    /// The series on the map, whether they are plotted or not.
    pub fn on_map(&self) -> &[SeriesKey] {
        &self.on_map
    }

    pub(crate) fn take_off(&mut self, gone: impl Fn(SeriesKey) -> bool) {
        self.on_map.retain(|&key| !gone(key));
    }

    pub fn colour(&self, path: &PathKey, dark: bool) -> Color32 {
        if let Some(custom) = self.custom.get(path) {
            return *custom;
        }
        let colours = &carbon::PATHS[usize::from(dark)];
        colours[self.colours.get(path).copied().unwrap_or(0) % colours.len()]
    }

    /// The place a path's colour has among those there are, if it is one of them.
    pub fn place_of_colour(&self, path: &PathKey) -> Option<usize> {
        let place = self.colours.get(path).filter(|_| !self.custom.contains_key(path));
        place.map(|place| place % carbon::PATHS[0].len())
    }

    /// Give a path a colour. Another that has it gets the one this had: no two have the same.
    pub(crate) fn set_colour(&mut self, path: &PathKey, colour: LineColour) {
        let place = match colour {
            LineColour::Custom(colour) => {
                self.custom.insert(path.clone(), colour);
                return;
            }
            LineColour::Place(place) | LineColour::Mark(place) => place,
        };
        let has = |p: &&PathKey| *p != path && self.place_of_colour(p) == Some(place);
        let other = self.shown.iter().find(has).cloned();
        self.custom.remove(path);
        let was = self.colours.insert(path.clone(), place);
        if let Some((other, was)) = other.zip(was) {
            self.colours.insert(other, was);
        }
    }

    /// Forget the files `gone`, whose series are no longer what they were.
    pub(crate) fn forget(&mut self, gone: &HashSet<FileId>) {
        self.positions.retain(|file, _| !gone.contains(file));
        self.edits.retain(|(file, _), _| !gone.contains(file));
        self.colours.retain(|path, _| !gone.contains(&path.file));
        self.custom.retain(|path, _| !gone.contains(&path.file));
        self.take_off(|key| gone.contains(&key.file));
        self.shown.retain(|path| !gone.contains(&path.file));
        let there = |path: &PathKey, _: &mut Path| gone.contains(&path.file);
        let old: Vec<Path> = self.paths.extract_if(there).map(|(_, p)| p).collect();
        if !old.is_empty() {
            crate::app::let_go(old.into_iter().map(|p| p.state).collect::<Vec<_>>());
        }
    }

    /// Give each path that is shown a place among the colours that no other of them has: the one
    /// it had, if that is still free.
    fn give_colours(&mut self) {
        let mut taken = HashSet::new();
        let mut without = Vec::new();
        for path in &self.shown {
            match self.colours.get(path) {
                Some(&place) if taken.insert(place) => {}
                _ => without.push(path.clone()),
            }
        }
        for path in without {
            let free = (0..).find(|place| !taken.contains(place)).unwrap_or(0);
            taken.insert(free);
            self.colours.insert(path, free);
        }
    }
}

impl App {
    /// What is plotted, and after it what is only on the map.
    pub(crate) fn shown_series(&self) -> Vec<SeriesKey> {
        let only = self.geo.on_map.iter().copied().filter(|&key| !self.pane.model.contains(key));
        self.pane.model.plotted().chain(only).collect()
    }

    /// The same with what is on a page of the Analysis tab: all whose samples are needed.
    pub(crate) fn drawn_series(&self) -> Vec<SeriesKey> {
        let mut all = self.shown_series();
        let there: std::collections::HashSet<SeriesKey> = all.iter().copied().collect();
        all.extend(self.analysis.pages.plotted().into_iter().filter(|key| !there.contains(key)));
        all
    }

    /// Put a series on the map, beside the path it was recorded on, and have its plot drawn in
    /// the same colours. One that had no colour map yet gets one no other on the map has.
    pub(crate) fn put_on_map(&mut self, key: SeriesKey) {
        if self.geo.on_map.contains(&key) || self.time_of(key).is_none() {
            return;
        }
        let taken: Vec<Scheme> =
            self.geo.on_map.iter().map(|&key| self.colour_map(key).scheme).collect();
        let free = Scheme::ALL.into_iter().find(|scheme| !taken.contains(scheme));
        let new = ColourMap { scheme: free.unwrap_or_default(), ..ColourMap::default() };
        self.colour_maps.entry(key).or_insert(new).in_plot = true;
        self.geo.on_map.push(key);
    }

    /// The time a series has, of the file it is in or was made from in the end: what a script
    /// makes of a series was recorded where that was.
    pub fn time_of(&self, key: SeriesKey) -> Option<(FileId, TimeBaseId)> {
        match self.root_of(key.into()) {
            post::MadeOf::Series(root) => Some((root.file, self.info(root)?.time_base)),
            // Of a group it is where all of that was, if it has one time.
            root => Some((root.file(), self.common_time(root)?)),
        }
    }

    /// The channels that say where a file was at one of its times.
    pub fn position(&self, file: FileId, time: TimeBaseId) -> Option<&Arc<Channels>> {
        self.geo.positions.get(&file)?.of(time)
    }

    /// The path a series was recorded on, if it is said.
    pub fn path_of(&self, key: SeriesKey) -> Option<PathKey> {
        let (file, time) = self.time_of(key)?;
        Some(PathKey { file, channels: self.position(file, time)?.clone() })
    }

    /// Where a series was recorded, if it is said, whether it is on the map or not.
    pub fn whereabouts(&self, key: SeriesKey) -> Option<Where> {
        let path = self.path_of(key)?;
        Some(Where {
            handle: self.handle_of(path.file)?,
            of: self.made_of(&path),
            ready: self.geo.track(&path).cloned(),
            channels: path.channels,
        })
    }

    /// The path a series is beside on the map, while there is a map to see.
    pub fn mapped_path(&self, key: SeriesKey) -> Option<PathKey> {
        let there = self.tab == Tab::Geospatial && self.geo.on_map.contains(&key);
        if there {
            self.path_of(key)
        } else {
            None
        }
    }

    /// The paths some series were recorded on, each once, in their order.
    pub fn paths_of(&self, keys: &[SeriesKey]) -> Vec<PathKey> {
        let mut out: Vec<PathKey> = Vec::new();
        for path in keys.iter().filter_map(|&key| self.path_of(key)) {
            if !out.contains(&path) {
                out.push(path);
            }
        }
        out
    }

    /// Why a series is not drawn beside a map: nobody said where it was recorded, or what was
    /// said makes no path. None where there is no map.
    pub fn unplaced(&self, key: SeriesKey) -> Option<String> {
        if self.tab != Tab::Geospatial {
            return None;
        }
        self.time_of(key)?;
        let Some(path) = self.path_of(key) else {
            return Some(tr!("map-no-position").to_owned());
        };
        match self.geo.state(&path) {
            Some(PathState::Failed(why)) => Some(why.clone()),
            _ => None,
        }
    }

    /// The other times of a file that have the same position as one of them, or like it none.
    pub fn alike(&self, file: FileId, time: TimeBaseId) -> usize {
        let Some(ds) = self.dataset(file) else { return 0 };
        let of = self.position(file, time);
        let others = ds.time_bases.iter().filter(|t| t.id != time && t.len > 0);
        others.filter(|t| self.position(file, t.id) == of).count()
    }

    /// Say where a file was at one of its times, or with None that it is not known. With
    /// `others` its other times that had the same position before, or like it none, get it too;
    /// but those that have channels of the same names themselves get those: a file with two
    /// drives in it has a position for each.
    pub fn set_position(
        &mut self,
        file: FileId,
        time: TimeBaseId,
        channels: Option<Channels>,
        others: bool,
    ) {
        let Some(ds) = self.file(file).and_then(|f| f.dataset.clone()) else { return };
        let before = self.position(file, time).cloned();
        let new = channels.map(Arc::new);
        let of = self.geo.positions.entry(file).or_default();
        if others {
            let alike: HashSet<TimeBaseId> = ds
                .time_bases
                .iter()
                .map(|t| t.id)
                .filter(|&t| of.of(t) == before.as_ref())
                .collect();
            if of.usual == before {
                of.usual = new.clone();
            }
            for own in of.own.values_mut().filter(|own| **own == before) {
                own.clone_from(&new);
            }
            if let Some(new) = &new {
                for (at, own) in namesakes(&ds, new) {
                    if at != time && alike.contains(&at) {
                        of.own.insert(at, Some(Arc::new(own)));
                    }
                }
            }
        }
        of.own.insert(time, new);
        // What is the usual one needs no entry, and follows it.
        let usual = of.usual.clone();
        of.own.retain(|_, own| *own != usual);
        self.geo.edits.retain(|(f, _), _| *f != file);
    }

    /// Have the paths of some series made, once there is a map to draw them on, and let go of
    /// those of others.
    pub(crate) fn want_paths(&mut self, of: &[SeriesKey]) {
        let shown = self.paths_of(of);
        let stays = |path: &PathKey| shown.contains(path);
        let gone: Vec<Path> =
            self.geo.paths.extract_if(|path, _| !stays(path)).map(|(_, p)| p).collect();
        if !gone.is_empty() {
            crate::app::let_go(gone.into_iter().map(|p| p.state).collect::<Vec<_>>());
        }
        if self.geo.shown != shown {
            self.geo.shown = shown;
            self.geo.give_colours();
        }
        if self.tab != Tab::Geospatial {
            return;
        }
        for key in self.geo.shown.clone() {
            let Some(handle) = self.handle_of(key.file) else { continue };
            let of = self.made_of(&key);
            if self.geo.paths.get(&key).is_some_and(|p| p.of == of) {
                continue;
            }
            self.geo.next_stamp += 1;
            let stamp = self.geo.next_stamp;
            // The path as it was stays until there is the new one.
            let was = self.geo.paths.remove(&key).map(|p| p.state);
            let state = match &of {
                Err(why) => PathState::Failed(why.clone()),
                Ok(of) => {
                    path_job(&self.jobs, handle, key.clone(), stamp, of.clone());
                    was.filter(|s| matches!(s, PathState::Ready(_))).unwrap_or(PathState::Loading)
                }
            };
            self.geo.paths.insert(key, Path { of, stamp, state });
        }
    }

    /// Take a path that was made, unless it was asked for anew since.
    pub(crate) fn path_made(&mut self, key: PathKey, stamp: u64, result: Result<Track, String>) {
        let Some(path) = self.geo.paths.get_mut(&key).filter(|p| p.stamp == stamp) else { return };
        path.state = match result {
            Ok(track) => PathState::Ready(Arc::new(track)),
            Err(why) => PathState::Failed(why),
        };
    }

    /// What a path is to be made of, or why none can be.
    fn made_of(&self, path: &PathKey) -> Result<MadeOf, String> {
        let ds = self.dataset(path.file).ok_or(tr!("chrome-notice-not-open"))?;
        let mut metres = path.channels.kind == Kind::LatLon;
        let mut times = Vec::new();
        let mut factors = [Vec::new(), Vec::new()];
        for (ids, factors) in [&path.channels.x, &path.channels.y].into_iter().zip(&mut factors) {
            for &id in ids {
                let s = ds.series(id).ok_or(tr!("map-channel-gone"))?;
                let unit = self.unit_of(SeriesKey { file: path.file, series: id });
                let factor = match path.channels.kind {
                    Kind::LatLon => to_degrees(&unit),
                    Kind::Plane => to_metres(&unit),
                };
                let factor = factor.map_err(|_| {
                    let unit = units::shown(unit.label());
                    match path.channels.kind {
                        Kind::LatLon => tr!("map-no-angle", name = s.name, unit = unit),
                        Kind::Plane => tr!("map-no-length", name = s.name, unit = unit),
                    }
                })?;
                metres |= factor.is_some();
                factors.push(factor.unwrap_or(1.0));
                if !times.iter().any(|t: &TimeBase| t.id == s.time_base) {
                    times.extend(ds.time_base(s.time_base).cloned());
                }
            }
        }
        Ok(MadeOf { factors, metres, times })
    }

    /// What a path is called: the file, and of several in one file the group its channels are
    /// in, or else their names.
    pub fn path_name(&self, path: &PathKey) -> Name {
        let file = self.file_name(path.file);
        let others = || self.geo.shown.iter().filter(|p| p.file == path.file && *p != path);
        if others().next().is_none() {
            return file;
        }
        let group = |p: &PathKey| {
            let ds = self.dataset(p.file)?;
            Some(ds.group(ds.series(*p.channels.y.first()?)?.group?)?.name.clone())
        };
        let own = group(path).filter(|own| others().all(|p| group(p).as_ref() != Some(own)));
        let own =
            own.unwrap_or_else(|| self.channel_names(path.file, &path.channels.y).to_string());
        file.with(" › ").with(&own)
    }

    /// The channels a path is made of, as they are said beside its name.
    pub fn position_name(&self, path: &PathKey) -> Name {
        let of = |ids| self.channel_names(path.file, ids);
        let (x, y) = (of(&path.channels.x), of(&path.channels.y));
        // As a place is written.
        let [first, second] = if path.channels.kind == Kind::LatLon { [y, x] } else { [x, y] };
        first.with(", ").and(&second)
    }

    /// The names of some channels that are added up.
    pub fn channel_names(&self, file: FileId, ids: &[SeriesId]) -> Name {
        let names = ids.iter().map(|&series| self.series_name(SeriesKey { file, series }));
        Name::joined(&names.collect::<Vec<_>>(), " + ")
    }
}

/// The channels with the names of these that other times of the file have, each time that has
/// one for every one of them.
fn namesakes(ds: &tsmodel::Dataset, of: &Channels) -> Vec<(TimeBaseId, Channels)> {
    let ids = || of.x.iter().chain(&of.y);
    let Some(names) = ids().map(|&id| ds.series(id).map(|s| s.name.as_str())).collect() else {
        return Vec::new();
    };
    let names: Vec<&str> = names;
    let mut found: HashMap<TimeBaseId, HashMap<&str, SeriesId>> = HashMap::new();
    for s in ds.series.iter().filter(|s| s.dtype.is_numeric() && names.contains(&s.name.as_str())) {
        found.entry(s.time_base).or_default().entry(&s.name).or_insert(s.id);
    }
    let mut out: Vec<_> = found
        .into_iter()
        .filter_map(|(time, by_name)| {
            let ids: Option<Vec<SeriesId>> =
                names.iter().map(|name| by_name.get(name).copied()).collect();
            let mut x = ids?;
            let y = x.split_off(of.x.len());
            Some((time, Channels { kind: of.kind, x, y }))
        })
        .collect();
    out.sort_by_key(|(time, _)| *time);
    out
}

/// What makes degrees of values in a unit, or None if it does not say what they are in: they
/// are taken for degrees. An error where it says they are no angle.
fn to_degrees(unit: &Unit) -> Result<Option<f64>, &'static str> {
    if units::says_nothing(unit) {
        return Ok(None);
    }
    let code = unit.ucum.as_deref().unwrap_or_default();
    match code {
        "deg" => return Ok(Some(1.0)),
        "'" => return Ok(Some(1.0 / 60.0)),
        "''" => return Ok(Some(1.0 / 3600.0)),
        _ => {}
    }
    let angle = units::classify(unit) == Some(Measure::Angle);
    units::base_factor(code).filter(|_| angle).map(|f| Some(f.to_degrees())).ok_or("angle")
}

/// What makes metres of values in a unit, or None if it does not say what they are in. An error
/// where it says they are no length.
fn to_metres(unit: &Unit) -> Result<Option<f64>, &'static str> {
    if units::says_nothing(unit) {
        return Ok(None);
    }
    let length = units::classify(unit) == Some(Measure::Displacement);
    let factor = unit.ucum.as_deref().and_then(units::base_factor).filter(|_| length);
    factor.map(Some).ok_or("length")
}

/// What x and y are multiplied by to be distances -- in metres, if they are in degrees -- for
/// positions in the range `[x0, x1, y0, y1]`. A degree of longitude is as long as it is in the
/// middle of them, which is near enough for what cannot be told apart on a map; how far it is
/// from one to another is for [`basemap::distance`] to say.
pub fn scale(kind: Kind, [.., y0, y1]: [f64; 4]) -> [f64; 2] {
    match kind {
        Kind::Plane => [1.0, 1.0],
        Kind::LatLon => {
            let degree = basemap::EARTH.to_radians();
            // At a pole there would be no east and west at all.
            let across = ((y0 + y1) / 2.0).to_radians().cos().max(1e-3);
            [degree * across, degree]
        }
    }
}

/// Where something was recorded, for another thread to find out.
pub struct Where {
    handle: Arc<DatasetHandle>,
    channels: Arc<Channels>,
    of: Result<MadeOf, String>,
    /// The path, if it was made already.
    ready: Option<Arc<Track>>,
}

impl Where {
    /// The way it took, which may have to be read first.
    pub fn track(&self) -> Result<Arc<Track>, String> {
        match (&self.ready, &self.of) {
            (Some(track), _) => Ok(track.clone()),
            (None, Ok(of)) => track_of(&self.handle, &self.channels, of).map(Arc::new),
            (None, Err(why)) => Err(why.clone()),
        }
    }

    pub fn kind(&self) -> Kind {
        self.channels.kind
    }

    /// Whether the distances on it are in metres, and not in nobody says what.
    pub fn metres(&self) -> bool {
        self.of.as_ref().is_ok_and(|of| of.metres)
    }
}

/// Make a path, on another thread.
fn path_job(jobs: &Jobs, handle: Arc<DatasetHandle>, key: PathKey, stamp: u64, of: MadeOf) {
    jobs.spawn(move |send| {
        let make = || track_of(&handle, &key.channels, &of);
        // A panic is a bug, but must not leave the path loading for ever.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make))
            .unwrap_or_else(|_| Err(tr!("map-path-bug").to_owned()));
        send(Msg::Path { key, stamp, result });
    });
}

fn track_of(handle: &DatasetHandle, channels: &Channels, of: &MadeOf) -> Result<Track, String> {
    let ids: Vec<SeriesId> = channels.x.iter().chain(&channels.y).copied().collect();
    if let Some((_, e)) = handle.load_many(&ids).into_iter().next() {
        return Err(text::quoted(e));
    }
    let (tx, mut x) = summed(handle, &channels.x, &of.factors[0])?;
    let (ty, mut y) = summed(handle, &channels.y, &of.factors[1])?;
    let time = |id| handle.time(id).map(|t| t.to_vec()).map_err(text::quoted);
    let kind = channels.kind;
    if kind == Kind::LatLon {
        go_on(&mut x);
    }
    // A receiver that does not know where it is says so, in a file that tells, by samples that
    // are not valid; else by what is nowhere, or by 0, 0, which is in the sea off Ghana.
    let known = |x: f64, y: f64| {
        let nowhere = kind == Kind::LatLon && (y.abs() > 90.0 || (x == 0.0 && y == 0.0));
        x.is_finite() && y.is_finite() && !nowhere
    };
    let scale = |bounds| scale(kind, bounds);
    let apart = |[sx, sy]: [f64; 2], a: [f64; 2], b: [f64; 2]| match kind {
        Kind::LatLon => basemap::distance(a, b),
        Kind::Plane => ((b[0] - a[0]) * sx).hypot((b[1] - a[1]) * sy),
    };
    // In a table with a row for whatever comes in there may be none that has both of them.
    let both = x.iter().zip(&y).filter(|(x, y)| x.is_finite() && y.is_finite()).count();
    let either = [&x, &y].map(|v| v.iter().filter(|v| v.is_finite()).count());
    let track = if tx == ty && 2 * both >= either[0].min(either[1]) {
        let t = time(tx)?;
        let all = x.len().min(y.len()).min(t.len());
        let (t, x, y) = (&t[..all], &mut x[..all], &mut y[..all]);
        for (x, y) in x.iter_mut().zip(y.iter_mut()).filter(|(x, y)| !known(**x, **y)) {
            (*x, *y) = (f64::NAN, f64::NAN);
        }
        let mut kept = vec![false; all];
        let usual = held::release(t, &mut [x, y], &mut kept);
        let samples = (0..all).filter(|&i| kept[i]).map(|i| (t[i], x[i], y[i]));
        let track = Track::measured(samples, scale, apart);
        match usual {
            Some(usual) => track.map(|track| track.measured_every(usual.time)),
            None => track,
        }
    } else {
        // Each with times of its own: at those of the one that has more of them, the other is
        // between its samples.
        let (mut tx, mut ty) = (time(tx)?, time(ty)?);
        for (t, v) in [(&mut tx, &mut x), (&mut ty, &mut y)] {
            t.resize(v.len(), f64::NAN);
            // On its own a 0 may be no degree at all: nothing is on its way there.
            let zero = |v: f64| kind == Kind::LatLon && v == 0.0;
            let mut of: Vec<f64> = v.iter().map(|&v| if zero(v) { f64::NAN } else { v }).collect();
            held::release(t, &mut [&mut of], &mut vec![false; v.len()]);
            v.iter_mut().zip(of).filter(|(_, of)| !of.is_nan()).for_each(|(v, of)| *v = of);
        }
        let x_has = x.len() >= y.len();
        let (more, fewer) = if x_has { ((&tx, &x), (&ty, &y)) } else { ((&ty, &y), (&tx, &x)) };
        let others = fewer.0.iter().zip(fewer.1).map(|(&t, &v)| (t, v, 0.0));
        let other = Track::new(others, |_| [1.0, 1.0]);
        let at = |t: f64| other.as_ref().and_then(|o| o.at(t)).map_or(f64::NAN, |[v, _]| v);
        let samples = more.0.iter().zip(more.1).map(|(&t, &v)| {
            let (x, y) = if x_has { (v, at(t)) } else { (at(t), v) };
            if known(x, y) {
                (t, x, y)
            } else {
                (t, f64::NAN, f64::NAN)
            }
        });
        Track::measured(samples, scale, apart)
    };
    track.ok_or_else(|| match kind {
        Kind::LatLon => tr!("map-no-places").to_owned(),
        Kind::Plane => tr!("map-no-pairs").to_owned(),
    })
}

/// Have longitudes go on where they jump from 180° east to 180° west, or from 360° to 0°: what
/// drives over that would be between the two on the way, once around the Earth. The first of
/// them is within 180°, whichever of the two its file counts by. What is no longitude is none
/// after that, and a 0 stays one: it may be said for not knowing.
fn go_on(longitudes: &mut [f64]) {
    let mut last = 0.0;
    for x in longitudes {
        if x.abs() > 360.0 {
            *x = f64::NAN;
        }
        if *x != 0.0 && x.is_finite() {
            *x -= 360.0 * ((*x - last) / 360.0).round();
            last = *x;
        }
    }
}

/// The sum of some channels that share a time, each times its factor, and that time. It is not
/// a number where one of them is none.
fn summed(
    handle: &DatasetHandle,
    ids: &[SeriesId],
    factors: &[f64],
) -> Result<(TimeBaseId, Vec<f64>), String> {
    let ds = handle.dataset();
    let mut out: Option<(TimeBaseId, Vec<f64>)> = None;
    for (&id, &factor) in ids.iter().zip(factors) {
        let s = ds.series(id).ok_or(tr!("map-channel-gone"))?;
        let values = handle.series(id).map_err(text::quoted)?;
        let values = F64s::of(&values).ok_or_else(|| tr!("map-no-numbers", name = s.name))?;
        match &mut out {
            None => out = Some((s.time_base, values.iter().map(|v| v * factor).collect())),
            Some((time, sum)) => {
                if *time != s.time_base || sum.len() != values.len() {
                    return Err(tr!("map-other-times", name = s.name));
                }
                sum.iter_mut().zip(values.iter()).for_each(|(sum, v)| *sum += v * factor);
            }
        }
    }
    out.ok_or_else(|| tr!("map-axis-empty").to_owned())
}

/// What lengths up to `most` metres are written in, and how many of it are a metre.
pub fn length_unit(most: f64) -> (&'static str, f64) {
    if most >= 2000.0 {
        ("km", 1e-3)
    } else if most >= 1.0 || most <= 0.0 {
        ("m", 1.0)
    } else {
        ("mm", 1e3)
    }
}

/// A place as it is written, with as many digits as tell it from one `metres` away.
pub fn place_said(place: [f64; 2], metres: f64) -> String {
    let said = i18n::localised(basemap::coordinates(place, metres));
    let letter = |c: char| match c {
        'N' => tr!("map-rose-north").to_owned(),
        'E' => tr!("map-rose-east").to_owned(),
        'S' => tr!("map-rose-south").to_owned(),
        'W' => tr!("map-rose-west").to_owned(),
        c => c.to_string(),
    };
    said.chars().map(letter).collect()
}

/// A distance as it is written, in metres or in nobody says what.
pub fn distance(d: f64, metres: bool) -> String {
    if !metres {
        return text::reading(d);
    }
    let (unit, per) = length_unit(d);
    format!("{} {unit}", text::reading(d * per))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_make_degrees_and_metres() {
        let unit = Unit::from_raw;
        assert_eq!(to_degrees(&unit("deg")), Ok(Some(1.0)));
        assert_eq!(to_degrees(&unit("°")), Ok(Some(1.0)));
        assert_eq!(to_degrees(&Unit::none()), Ok(None));
        let rad = to_degrees(&unit("rad")).unwrap().unwrap();
        assert!((rad * std::f64::consts::PI - 180.0).abs() < 1e-12);
        assert_eq!(to_degrees(&unit("'")), Ok(Some(1.0 / 60.0)));
        assert_eq!(to_degrees(&unit("m/s²")), Err("angle"));
        assert_eq!(to_metres(&unit("mm")), Ok(Some(1e-3)));
        assert_eq!(to_metres(&unit("km")), Ok(Some(1e3)));
        assert_eq!(to_metres(&unit("-")), Ok(None));
        assert_eq!(to_metres(&unit("deg")), Err("length"));
    }

    #[test]
    fn a_degree_of_longitude_gets_shorter_to_the_north() {
        assert_eq!(scale(Kind::Plane, [0.0, 1.0, 50.0, 60.0]), [1.0, 1.0]);
        let [x, y] = scale(Kind::LatLon, [0.0, 1.0, 59.0, 61.0]);
        assert!((y - 111_195.08).abs() < 0.01, "{y}");
        assert!((x / y - 0.5).abs() < 1e-12);
        assert!(scale(Kind::LatLon, [0.0, 1.0, 90.0, 90.0])[0] > 0.0);
    }

    #[test]
    fn longitudes_go_on_over_the_other_side_of_the_earth() {
        let of = |v: &[f64]| {
            let mut v = v.to_vec();
            go_on(&mut v);
            v
        };
        assert_eq!(of(&[179.5, 180.0, -179.5, -179.0]), [179.5, 180.0, 180.5, 181.0]);
        assert_eq!(of(&[-179.5, 179.5, -179.5]), [-179.5, -180.5, -179.5]);
        // Counted from 0 to 360, over Greenwich; and that is where a file that counts from -180
        // has it.
        assert_eq!(of(&[359.5, 0.5, 359.0]), [-0.5, 0.5, -1.0]);
        // What is no place leaves the others where they are.
        let v = of(&[179.5, 0.0, f64::NAN, 1e10, f64::INFINITY, -179.5]);
        assert_eq!((v[0], v[1], v[5]), (179.5, 0.0, 180.5));
        assert!(v[2..5].iter().all(|x| x.is_nan()), "{v:?}");
        assert_eq!(of(&[11.5, 11.6]), [11.5, 11.6]);
    }

    #[test]
    fn distances_are_written_in_the_unit_that_suits_them() {
        assert_eq!(distance(0.0, true), "0 m");
        assert_eq!(distance(0.25, true), "250 mm");
        assert_eq!(distance(1133.47, true), "1133.47 m");
        assert_eq!(distance(250_055.3, true), "250.055 km");
        assert_eq!(distance(250.5, false), "250.5");
    }

    #[test]
    fn a_path_keeps_its_colour_and_no_two_shown_have_the_same() {
        let path = |file| PathKey {
            file,
            channels: Arc::new(Channels { kind: Kind::Plane, x: vec![], y: vec![] }),
        };
        let mut geo = Geo::default();
        let places = |geo: &mut Geo, shown: &[FileId]| {
            geo.shown = shown.iter().map(|&f| path(f)).collect();
            geo.give_colours();
            shown.iter().map(|&f| geo.colours[&path(f)]).collect::<Vec<_>>()
        };
        assert_eq!(places(&mut geo, &[1, 2, 3]), [0, 1, 2]);
        assert_eq!(places(&mut geo, &[3, 2]), [2, 1]);
        // The first place was free meanwhile, and is another's now.
        assert_eq!(places(&mut geo, &[3, 4]), [2, 0]);
        assert_eq!(places(&mut geo, &[3, 4, 1]), [2, 0, 1]);
        // One that is given another's colour changes it for its own.
        geo.set_colour(&path(3), LineColour::Place(0));
        assert_eq!(places(&mut geo, &[3, 4, 1]), [0, 2, 1]);
        geo.set_colour(&path(3), LineColour::Place(4));
        assert_eq!(places(&mut geo, &[3, 4, 1]), [4, 2, 1]);
        geo.set_colour(&path(1), LineColour::Custom(Color32::YELLOW));
        assert_eq!(
            (geo.colour(&path(1), true), geo.place_of_colour(&path(1))),
            (Color32::YELLOW, None)
        );
        geo.set_colour(&path(1), LineColour::Place(1));
        assert_eq!(geo.colour(&path(1), true), carbon::PATHS[1][1]);
    }
}
