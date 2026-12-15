//! The application: opened files, what is plotted, what is selected, and the frame that
//! draws the three panels around them.
//!
//! Panels do not change the state while they draw; they queue [`Action`]s, which are
//! applied once the frame is laid out. That keeps every change in one place, and lets the
//! self-test drive the app the same way a click does.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use egui::{Color32, Ui};
use plotcore::Rgba;
use tsmodel::{Dataset, GroupId, SeriesInfo, TimeBaseId, TimeOverride, Unit};

use crate::files::{
    dbc_job, open_job, pick_job, series_job, DbcApplied, DbcSource, FileId, Jobs, Msg, OpenFile,
    Pick, Prepared, SeriesKey, Status,
};
use crate::layout::{Dragged, GroupMode, ItemId, Target};
use crate::pane::PaneState;
use crate::settings::Settings;
use crate::style::LineStyle;
use crate::tree::TreeState;
use crate::units::{self, UnitConvert};

/// Shift, offset and scale of one series, as the right panel sets them: x' = t + shift,
/// y' = (y + offset) * scale -- shift first, then offset, then scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub shift: f64,
    pub offset: f64,
    pub scale: f64,
}

impl Default for Transform {
    fn default() -> Self {
        Transform { shift: 0.0, offset: 0.0, scale: 1.0 }
    }
}

impl Transform {
    pub fn is_identity(&self) -> bool {
        *self == Transform::default()
    }

    pub fn y(&self, y: f64) -> f64 {
        (y + self.offset) * self.scale
    }
}

/// A unit conversion in force for one series: values are multiplied by `factor` — last,
/// after shift, offset and scale — and `label` is the unit the plot then shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Conversion {
    pub label: String,
    pub factor: f64,
}

#[derive(Clone)]
pub enum SeriesData {
    Loading,
    Ready(Arc<Prepared>),
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Selection {
    #[default]
    None,
    File(FileId),
    Group(FileId, GroupId),
    Series(SeriesKey),
}

pub enum Action {
    Open(Vec<PathBuf>),
    OpenDialog,
    Toggle(SeriesKey),
    Plot(SeriesKey),
    /// Plot every one of these not plotted yet, each on its own (Select All).
    PlotAll(Vec<SeriesKey>),
    Unplot(SeriesKey),
    PlotGroup(Vec<SeriesKey>, GroupMode),
    Select(Selection),
    RemoveAll,
    CloseFile(FileId),
    /// Ask for a DBC file for one file's CAN frames.
    DbcDialog(FileId),
    /// Ask for a DBC file for every open file's CAN frames.
    DbcDialogAll,
    ApplyDbc(FileId, String, DbcSource),
    /// Apply a DBC file to every open file that holds CAN frames and does not have it yet.
    ApplyDbcAll(String, DbcSource),
    SetTime(FileId, TimeBaseId, TimeOverride),
    Reopen(FileId, tsio::ParquetLayout),
    Drop(Dragged, Target),
    RemoveItem(ItemId),
    Ungroup(ItemId),
    /// Take one plot out of its group, to stand alone right below it.
    Detach(ItemId, SeriesKey),
    /// Show only a plot's or a group's header, or all of it again.
    SetCollapsed(ItemId, bool),
    SetMode(ItemId, GroupMode),
    SetTransform(SeriesKey, Transform),
    /// The right panel's "Convert to".
    SetConvert(SeriesKey, UnitConvert),
    /// A unit assigned to a series that has none, or None to take it away again.
    SetUnit(SeriesKey, Option<Unit>),
    /// What a series' Plot Options set.
    SetStyle(SeriesKey, LineStyle),
    FitAll,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    pub error: bool,
}

/// Drop `garbage` -- plots, a file's cache: hundreds of MB, whose freeing takes
/// milliseconds -- on a thread of its own rather than in a frame, and hand the memory back to
/// the system after. glibc keeps what a thread freed for that thread to use again: without
/// this, closing plots and files would not shrink the process.
pub fn let_go(garbage: impl Send + 'static) {
    let spawned = std::thread::Builder::new().name("let go".into()).spawn(move || {
        drop(garbage);
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            use std::sync::Mutex;
            // One at a time: a trim takes the allocator's locks.
            static TRIM: Mutex<()> = Mutex::new(());
            if let Ok(_one) = TRIM.try_lock() {
                // SAFETY: malloc_trim only returns free memory to the system.
                unsafe { libc::malloc_trim(0) };
            }
        }
    });
    // Without a thread, it is dropped here, as it would have been.
    drop(spawned);
}

pub struct App {
    pub files: Vec<OpenFile>,
    next_file: FileId,
    pub jobs: Jobs,
    pub tree: TreeState,
    pub pane: PaneState,
    /// Where the right panel drew a series' parts last frame.
    pub inspector: crate::inspector::Drawn,
    /// Where the Options menu and the Units window drew their widgets, for the self-test.
    pub chrome: crate::chrome::Last,
    /// The Units dialog while it is open, and what was picked in it so far: nothing of it
    /// is in force until it is applied.
    pub units_draft: Option<units::UnitsSettings>,
    pub selection: Selection,
    pub transforms: HashMap<SeriesKey, Transform>,
    /// Units assigned by hand to series the file left without one.
    pub unit_overrides: HashMap<SeriesKey, Unit>,
    /// "Convert to" set per series; a series not in here uses what the Units menu says.
    pub unit_picks: HashMap<SeriesKey, UnitConvert>,
    /// The unit assignment dialog open in the Information, and what was drafted in it.
    pub assign: Option<(SeriesKey, units::AssignDraft)>,
    /// Plot Options changed from a series' defaults.
    pub styles: HashMap<SeriesKey, LineStyle>,
    pub data: HashMap<SeriesKey, SeriesData>,
    stamps: HashMap<SeriesKey, u64>,
    next_stamp: u64,
    wanted: Vec<SeriesKey>,
    /// Each series' place in the palette, kept so it keeps its colour.
    colours: HashMap<SeriesKey, usize>,
    next_colour: usize,
    /// The palette of the settings, for a light and a dark ground.
    palettes: [Vec<Rgba>; 2],
    /// What the Options menu sets.
    pub settings: Settings,
    /// The theme of the last frame.
    pub dark: bool,
    pub notices: Vec<Notice>,
    pub options: tsio::OpenOptions,
    /// Bumped whenever a file or its dataset changes: the tree lists anew.
    pub generation: u64,
    actions: Vec<Action>,
}

impl Default for App {
    fn default() -> Self {
        App::new()
    }
}

impl App {
    pub fn new() -> App {
        App {
            files: Vec::new(),
            next_file: 1,
            jobs: Jobs::default(),
            tree: TreeState::default(),
            pane: PaneState::default(),
            inspector: crate::inspector::Drawn::default(),
            chrome: crate::chrome::Last::default(),
            units_draft: None,
            selection: Selection::None,
            transforms: HashMap::new(),
            unit_overrides: HashMap::new(),
            unit_picks: HashMap::new(),
            assign: None,
            styles: HashMap::new(),
            data: HashMap::new(),
            stamps: HashMap::new(),
            next_stamp: 0,
            wanted: Vec::new(),
            colours: HashMap::new(),
            next_colour: 0,
            palettes: [
                palette(crate::settings::DEFAULT_PALETTE, false),
                palette(crate::settings::DEFAULT_PALETTE, true),
            ],
            settings: Settings::default(),
            dark: true,
            notices: Vec::new(),
            options: tsio::OpenOptions::default(),
            generation: 1,
            actions: Vec::new(),
        }
    }

    /// Take settings, as the Options menu or the last run left them.
    pub fn set_settings(&mut self, settings: Settings) {
        if settings.palette != self.settings.palette {
            self.palettes = [palette(&settings.palette, false), palette(&settings.palette, true)];
        }
        self.settings = settings;
    }

    pub fn act(&mut self, action: Action) {
        self.actions.push(action);
    }

    pub fn file(&self, id: FileId) -> Option<&OpenFile> {
        self.files.iter().find(|f| f.id == id)
    }

    pub fn file_mut(&mut self, id: FileId) -> Option<&mut OpenFile> {
        self.files.iter_mut().find(|f| f.id == id)
    }

    pub fn dataset(&self, file: FileId) -> Option<&Arc<Dataset>> {
        self.file(file).and_then(|f| f.dataset.as_ref())
    }

    pub fn info(&self, key: SeriesKey) -> Option<&SeriesInfo> {
        self.dataset(key.file).and_then(|d| d.series(key.series))
    }

    pub fn transform(&self, key: SeriesKey) -> Transform {
        self.transforms.get(&key).copied().unwrap_or_default()
    }

    /// A series' unit: the one assigned by hand if there is one, else the file's.
    pub fn unit_of(&self, key: SeriesKey) -> Cow<'_, Unit> {
        if let Some(u) = self.unit_overrides.get(&key) {
            return Cow::Borrowed(u);
        }
        Cow::Owned(self.info(key).map(|s| s.unit.clone()).unwrap_or_else(Unit::none))
    }

    /// What quantity a series' unit is a unit of; None when its unit says nothing.
    pub fn measure(&self, key: SeriesKey) -> Option<units::Measure> {
        units::classify(&self.unit_of(key))
    }

    /// The "Convert to" in force for a series: what was set for it, else what the Units
    /// menu says for its quantity — on when the menu converts that quantity at all.
    pub fn conversion_of(&self, key: SeriesKey) -> UnitConvert {
        self.unit_picks.get(&key).cloned().unwrap_or_else(|| self.default_conversion(key))
    }

    /// What the Units menu says for a series: what it converts to until set otherwise.
    fn default_conversion(&self, key: SeriesKey) -> UnitConvert {
        let m = self.measure(key);
        let prefs = m.and_then(|m| self.settings.units.prefs(m));
        UnitConvert {
            enabled: m.is_some_and(|m| m.is_menu()) && prefs.is_some_and(|p| p.auto),
            pick: prefs.map(|p| p.pick.clone()).unwrap_or_default(),
        }
    }

    /// The conversion a plotted series is drawn with: its factor and the unit to label the
    /// axis with, or None when values stay as they are.
    pub fn conversion(&self, key: SeriesKey) -> Option<Conversion> {
        let c = self.conversion_of(key);
        if !c.enabled {
            return None;
        }
        let code = self.unit_of(key).ucum.clone()?;
        let factor = units::convert_factor(&code, &c.pick)?;
        Some(Conversion { label: c.pick.label(), factor })
    }

    /// How a series is drawn: as its Plot Options set it, else as its type suggests.
    pub fn style(&self, key: SeriesKey) -> LineStyle {
        self.styles.get(&key).copied().unwrap_or_else(|| self.default_style(key))
    }

    fn default_style(&self, key: SeriesKey) -> LineStyle {
        let dtype = self.info(key).map_or(tsmodel::DType::F64, |s| s.dtype);
        LineStyle::default_for(dtype)
    }

    /// The colour a series is drawn in; given once and kept, so a series keeps its colour.
    pub fn colour(&mut self, key: SeriesKey) -> Rgba {
        let next = self.next_colour;
        let index = *self.colours.entry(key).or_insert(next);
        if index == next {
            self.next_colour += 1;
        }
        self.palette_colour(index)
    }

    fn palette_colour(&self, index: usize) -> Rgba {
        let palette = &self.palettes[usize::from(self.dark)];
        palette[index % palette.len()]
    }

    pub fn colour_of(&self, key: SeriesKey) -> Option<Color32> {
        self.colour_rgba(key).map(plotcore_egui::colour)
    }

    /// A series' colour, as the current theme draws it: plotcore's palettes differ on dark
    /// and light grounds.
    pub fn colour_rgba(&self, key: SeriesKey) -> Option<Rgba> {
        self.colours.get(&key).map(|&i| self.palette_colour(i))
    }

    /// How far a file's series move right when files are aligned on their recording start.
    pub fn file_offsets(&self, align: bool) -> HashMap<FileId, f64> {
        let mut out = HashMap::new();
        if !align {
            return out;
        }
        let starts: Vec<(FileId, i64)> = self
            .files
            .iter()
            .filter_map(|f| Some((f.id, f.dataset.as_ref()?.start_time_ns?)))
            .collect();
        let Some(first) = starts.iter().map(|(_, s)| *s).min() else { return out };
        for (id, s) in starts {
            out.insert(id, (s - first) as f64 * 1e-9);
        }
        out
    }

    pub fn notify(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        if error {
            eprintln!("multi-viewer: {text}");
        }
        self.notices.push(Notice { text, error });
        if self.notices.len() > 50 {
            self.notices.remove(0);
        }
    }

    // --- opening -------------------------------------------------------------------------

    pub fn open(&mut self, path: PathBuf) -> FileId {
        if let Some(f) = self.files.iter().find(|f| f.path == path) {
            let id = f.id;
            self.notify(format!("{} is open already", f.name()), false);
            return id;
        }
        let id = self.next_file;
        self.next_file += 1;
        let options = self.options.clone();
        self.files.push(OpenFile::new(id, path.clone(), options.clone()));
        open_job(&self.jobs, id, path, options);
        self.generation += 1;
        id
    }

    fn close(&mut self, id: FileId) {
        self.pane.model.remove_file(id);
        self.data.retain(|k, _| k.file != id);
        self.transforms.retain(|k, _| k.file != id);
        self.unit_overrides.retain(|k, _| k.file != id);
        self.unit_picks.retain(|k, _| k.file != id);
        self.styles.retain(|k, _| k.file != id);
        self.stamps.retain(|k, _| k.file != id);
        self.colours.retain(|k, _| k.file != id);
        if self.assign.as_ref().is_some_and(|(k, _)| k.file == id) {
            self.assign = None;
        }
        if let Some(at) = self.files.iter().position(|f| f.id == id) {
            // Its cache goes when the last plot of it has let go of its samples too.
            let_go(self.files.remove(at));
        }
        if match self.selection {
            Selection::File(f) | Selection::Group(f, _) => f == id,
            Selection::Series(k) => k.file == id,
            Selection::None => false,
        } {
            self.selection = Selection::None;
        }
        self.generation += 1;
    }

    // --- messages from jobs -----------------------------------------------------------

    pub fn poll(&mut self) {
        for msg in self.jobs.poll() {
            self.handle(msg);
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Opened { file, result } => {
                let Some(f) = self.file_mut(file) else { return };
                match result {
                    Ok(opened) => {
                        let small = tsio::is_small(&opened.handle, &f.options);
                        f.handle = Some(opened.handle);
                        f.embedded_dbcs = opened
                            .embedded_dbcs
                            .into_iter()
                            .map(|(n, b)| (n, Arc::new(b)))
                            .collect();
                        f.has_can = opened.has_can;
                        f.status = if small { Status::Loading } else { Status::Ready };
                        f.refresh();
                        let warnings = f.dataset.as_ref().map_or(0, |d| d.warnings.len());
                        let name = f.name();
                        if warnings > 0 {
                            self.notify(format!("{name}: opened with {warnings} warnings"), false);
                        }
                    }
                    Err(e) => {
                        let name = f.name();
                        f.status = Status::Failed(e.clone());
                        self.notify(format!("{name}: {e}"), true);
                    }
                }
                self.generation += 1;
            }
            Msg::Loaded { file, errors } => {
                let Some(f) = self.file_mut(file) else { return };
                f.status = Status::Ready;
                let name = f.name();
                let n = errors.len();
                f.load_errors = errors;
                if n > 0 {
                    self.notify(format!("{name}: {n} series could not be read"), true);
                }
                self.generation += 1;
            }
            Msg::Series { key, stamp, result } => {
                if self.stamps.get(&key) != Some(&stamp) {
                    return; // asked again since, or no longer wanted
                }
                match result {
                    Ok(p) => {
                        self.data.insert(key, SeriesData::Ready(p));
                    }
                    Err(e) => {
                        let name = self.info(key).map_or_else(String::new, |s| s.name.clone());
                        self.notify(format!("{name}: {e}"), true);
                        self.data.insert(key, SeriesData::Failed(e));
                    }
                }
            }
            Msg::Dbc { file, name, result } => {
                let Some(f) = self.file_mut(file) else { return };
                f.dbc_busy = false;
                match result {
                    Ok(report) => {
                        f.refresh();
                        let text = format!(
                            "{name}: {} signals of {} messages decoded from {} frames",
                            report.signals, report.messages, report.frames_decoded
                        );
                        f.dbcs.push(DbcApplied { name, report });
                        self.notify(text, false);
                    }
                    Err(e) => self.notify(format!("{name}: {e}"), true),
                }
                self.generation += 1;
            }
            Msg::Picked { paths, purpose } => {
                for p in paths {
                    if purpose == Pick::Open {
                        self.open(p);
                        continue;
                    }
                    let name = p
                        .file_name()
                        .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into());
                    let source = DbcSource::Path(p);
                    self.act(match purpose {
                        Pick::Dbc(file) => Action::ApplyDbc(file, name, source),
                        _ => Action::ApplyDbcAll(name, source),
                    });
                }
            }
        }
    }

    // --- series data ---------------------------------------------------------------------

    /// Make sure the samples of a plotted series are there or on their way.
    fn want(&mut self, key: SeriesKey) {
        if matches!(self.data.get(&key), Some(SeriesData::Ready(_) | SeriesData::Loading)) {
            return;
        }
        self.request(key, true);
    }

    /// Read a series (again); `show_loading` replaces what is drawn by a spinner meanwhile.
    fn request(&mut self, key: SeriesKey, show_loading: bool) {
        self.next_stamp += 1;
        self.stamps.insert(key, self.next_stamp);
        if show_loading || !self.data.contains_key(&key) {
            self.data.insert(key, SeriesData::Loading);
        }
        self.wanted.push(key);
    }

    /// Send what was asked for this frame, one job a file.
    fn flush_wanted(&mut self) {
        let mut by_file: BTreeMap<FileId, Vec<(tsmodel::SeriesId, u64)>> = BTreeMap::new();
        for key in std::mem::take(&mut self.wanted) {
            if let Some(&stamp) = self.stamps.get(&key) {
                by_file.entry(key.file).or_default().push((key.series, stamp));
            }
        }
        for (file, mut wanted) in by_file {
            wanted.sort();
            wanted.dedup_by_key(|(id, _)| *id);
            match self.file(file).and_then(|f| f.handle.clone()) {
                Some(handle) => series_job(&self.jobs, handle, file, wanted),
                None => {
                    for (id, _) in wanted {
                        let key = SeriesKey { file, series: id };
                        self.data.insert(key, SeriesData::Failed("the file is not open".into()));
                    }
                }
            }
        }
    }

    // --- actions ------------------------------------------------------------------------

    pub fn apply_actions(&mut self) {
        // Applying one can queue another (a picked DBC file); run until none are left.
        while !self.actions.is_empty() {
            for action in std::mem::take(&mut self.actions) {
                self.apply(action);
            }
        }
        // Whatever is plotted needs its samples.
        let plotted: Vec<SeriesKey> = self.pane.model.plotted().collect();
        for &key in &plotted {
            self.want(key);
            self.colour(key);
        }
        // What is no longer plotted lets go of its copy for plotting (the file's cache keeps
        // the samples).
        self.data.retain(|k, _| plotted.contains(k));
        self.stamps.retain(|k, _| plotted.contains(k));
        self.flush_wanted();
    }

    fn plottable(&self, key: SeriesKey) -> bool {
        self.info(key).is_some_and(|s| s.dtype.is_plottable())
    }

    fn apply(&mut self, action: Action) {
        match action {
            Action::Open(paths) => {
                for p in paths {
                    self.open(p);
                }
            }
            Action::OpenDialog => {
                let start = self.files.last().and_then(|f| f.path.parent().map(PathBuf::from));
                pick_job(&self.jobs, Pick::Open, start.as_deref());
            }
            Action::Toggle(key) => {
                if self.pane.model.contains(key) {
                    self.pane.model.remove(key);
                } else if self.plottable(key) {
                    self.pane.reveal = Some(self.pane.model.add(key));
                }
            }
            Action::Plot(key) => {
                if self.plottable(key) {
                    self.pane.reveal = Some(self.pane.model.add(key));
                }
            }
            Action::PlotAll(keys) => {
                for key in keys {
                    if !self.pane.model.contains(key) && self.plottable(key) {
                        self.pane.reveal = Some(self.pane.model.add(key));
                    }
                }
            }
            Action::Unplot(key) => {
                self.pane.model.remove(key);
            }
            Action::PlotGroup(keys, mode) => {
                let keys: Vec<SeriesKey> =
                    keys.into_iter().filter(|&k| self.plottable(k)).collect();
                self.pane.reveal = self.pane.model.add_group(&keys, mode);
            }
            Action::Select(s) => {
                if let Selection::Series(k) = s {
                    self.pane.reveal = self.pane.model.item_of(k).or(self.pane.reveal);
                }
                self.selection = s;
            }
            Action::RemoveAll => self.pane.model.clear(),
            Action::CloseFile(id) => self.close(id),
            Action::DbcDialog(file) => {
                let start = self.file(file).and_then(|f| f.path.parent().map(PathBuf::from));
                pick_job(&self.jobs, Pick::Dbc(file), start.as_deref());
            }
            Action::DbcDialogAll => {
                let start = self
                    .files
                    .iter()
                    .find(|f| f.has_can)
                    .and_then(|f| f.path.parent().map(PathBuf::from));
                pick_job(&self.jobs, Pick::DbcAll, start.as_deref());
            }
            Action::ApplyDbcAll(name, source) => {
                let files: Vec<FileId> = self
                    .files
                    .iter()
                    .filter(|f| f.has_can && f.handle.is_some())
                    .filter(|f| !f.dbcs.iter().any(|d| d.name == name))
                    .map(|f| f.id)
                    .collect();
                if files.is_empty() {
                    self.notify(
                        format!("{name}: every file with CAN frames has it already"),
                        false,
                    );
                }
                for file in files {
                    self.apply(Action::ApplyDbc(file, name.clone(), source.clone()));
                }
            }
            Action::ApplyDbc(file, name, source) => {
                let Some(f) = self.file_mut(file) else { return };
                let Some(handle) = f.handle.clone() else { return };
                f.dbc_busy = true;
                dbc_job(&self.jobs, handle, file, name, source);
            }
            Action::SetTime(file, tb, change) => {
                let Some(f) = self.file_mut(file) else { return };
                let Some(handle) = f.handle.clone() else { return };
                match handle.set_time_override(tb, change) {
                    Ok(()) => {
                        f.refresh();
                        // Every plotted series on that time base is read again.
                        let ds = handle.dataset();
                        let again: Vec<SeriesKey> = self
                            .pane
                            .model
                            .plotted()
                            .filter(|k| {
                                k.file == file
                                    && ds.series(k.series).is_some_and(|s| s.time_base == tb)
                            })
                            .collect();
                        for key in again {
                            self.request(key, false);
                        }
                        self.generation += 1;
                    }
                    Err(e) => self.notify(e.to_string(), true),
                }
            }
            Action::Reopen(file, layout) => {
                let Some(f) = self.file_mut(file) else { return };
                let path = f.path.clone();
                let mut options = f.options.clone();
                options.parquet_layout = layout;
                // The series are new: what was plotted of the file goes.
                *f = OpenFile::new(file, path.clone(), options.clone());
                self.pane.model.remove_file(file);
                self.transforms.retain(|k, _| k.file != file);
                self.unit_overrides.retain(|k, _| k.file != file);
                self.unit_picks.retain(|k, _| k.file != file);
                self.styles.retain(|k, _| k.file != file);
                if self.assign.as_ref().is_some_and(|(k, _)| k.file == file) {
                    self.assign = None;
                }
                if matches!(self.selection, Selection::Series(k) if k.file == file)
                    || matches!(self.selection, Selection::Group(f, _) if f == file)
                {
                    self.selection = Selection::File(file);
                }
                open_job(&self.jobs, file, path, options);
                self.generation += 1;
            }
            Action::Drop(dragged, target) => {
                if let Dragged::Series(key) = dragged {
                    if !self.plottable(key) {
                        return;
                    }
                }
                if self.pane.model.drop(dragged, target) {
                    self.pane.reveal = match dragged {
                        Dragged::Series(k) | Dragged::Member(_, k) => self.pane.model.item_of(k),
                        Dragged::Item(id) => self.pane.model.item(id).map(|i| i.id),
                    };
                }
            }
            Action::RemoveItem(id) => self.pane.model.remove_item(id),
            Action::Ungroup(id) => self.pane.model.ungroup(id),
            Action::Detach(id, key) => {
                if self.pane.model.detach(id, key) {
                    self.pane.reveal = self.pane.model.item_of(key);
                }
            }
            Action::SetCollapsed(id, collapsed) => {
                if let Some(item) = self.pane.model.item_mut(id) {
                    item.collapsed = collapsed;
                    if !collapsed {
                        self.pane.reveal = Some(id);
                    }
                }
            }
            Action::SetMode(id, mode) => {
                if let Some(item) = self.pane.model.item_mut(id) {
                    item.mode = mode;
                }
            }
            Action::SetTransform(key, t) => {
                if t.is_identity() {
                    self.transforms.remove(&key);
                } else {
                    self.transforms.insert(key, t);
                }
            }
            Action::SetConvert(key, c) => {
                // What the Units menu says for this series' quantity needs no entry, and
                // follows the menu from then on.
                if c == self.default_conversion(key) {
                    self.unit_picks.remove(&key);
                } else {
                    self.unit_picks.insert(key, c);
                }
            }
            Action::SetUnit(key, unit) => {
                match unit {
                    Some(u) => {
                        self.unit_overrides.insert(key, u);
                    }
                    None => {
                        self.unit_overrides.remove(&key);
                    }
                }
                // Its quantity changed, so the derived conversion may have too.
                self.unit_picks.remove(&key);
                self.assign = None;
            }
            Action::SetStyle(key, style) => {
                if style == self.default_style(key) {
                    self.styles.remove(&key);
                } else {
                    self.styles.insert(key, style);
                }
            }
            Action::FitAll => self.pane.fit_all(),
        }
    }

    // --- the frame ---------------------------------------------------------------------

    /// One frame: take what the jobs found, draw, then apply what the user did.
    pub fn draw(&mut self, ui: &mut Ui) {
        crate::carbon::install(ui.ctx());
        let theme = self.settings.theme.preference();
        if ui.ctx().options(|o| o.theme_preference) != theme {
            ui.ctx().set_theme(theme);
        }
        self.dark = ui.visuals().dark_mode;
        self.poll();
        let dropped: Vec<PathBuf> = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if !dropped.is_empty() {
            self.act(Action::Open(dropped));
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O)) {
            self.act(Action::OpenDialog);
        }

        // Carbon's header, then the panels on the theme's ground, a subtle line between them.
        let t = crate::carbon::of(ui);
        let frame = |x: i8, y: i8| {
            egui::Frame::new().fill(t.background).inner_margin(egui::Margin::symmetric(x, y))
        };
        egui::Panel::top("toolbar")
            .frame(egui::Frame::new().fill(crate::carbon::header::BACKGROUND))
            .exact_size(crate::carbon::header::HEIGHT)
            .show_separator_line(false)
            .show(ui, |ui| crate::chrome::top_bar(ui, self));
        egui::Panel::bottom("status")
            .frame(frame(16, 0))
            .exact_size(24.0)
            .show(ui, |ui| crate::chrome::status_bar(ui, self));
        // Neither side panel may take the plots' room: the plots keep a third of the width.
        let width = ui.available_rect_before_wrap().width();
        let side_max = (width / 3.0).max(200.0);
        egui::Panel::left("files")
            .frame(frame(8, 8))
            .resizable(true)
            .default_size(320.0)
            .min_size(200.0)
            .max_size(side_max)
            .show(ui, |ui| crate::tree::show(ui, self));
        egui::Panel::right("info")
            .frame(frame(12, 8))
            .resizable(true)
            .default_size(340.0)
            .min_size(220.0)
            .max_size(side_max)
            .show(ui, |ui| crate::inspector::show(ui, self));
        egui::CentralPanel::default().show(ui, |ui| crate::pane::show(ui, self));

        // Options ▸ Units Menu: the table of quantities, a dialog over everything else.
        self.chrome.units = None;
        if let Some(mut draft) = self.units_draft.take() {
            let mut geom = units::MenuGeom::default();
            match units::window(ui.ctx(), &mut draft, Some(&mut geom)) {
                None => self.units_draft = Some(draft),
                Some(false) => {}
                Some(true) => {
                    let s = Settings { units: draft, ..self.settings.clone() };
                    self.set_settings(s);
                }
            }
            self.chrome.units = Some(geom);
        }
        crate::chrome::window_edges(ui);

        self.apply_actions();
        if self.jobs.busy() > 0 {
            // Spinners turn while anything is being read.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Plain wheel turns over a plot zoom time: plotcore zooms x with Shift held. Not those
    /// over a menu or a dialog that lies over a plot: a list in it scrolls.
    pub fn wheel_zooms_time(&self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let mut at = ctx.input(|i| i.pointer.latest_pos());
        let over_plot = |p: egui::Pos2| {
            self.pane.over_plot(p)
                && ctx.layer_id_at(p).is_none_or(|l| l.order == egui::Order::Background)
        };
        for event in &mut input.events {
            match event {
                egui::Event::PointerMoved(p) => at = Some(*p),
                egui::Event::MouseWheel { modifiers, .. }
                    if modifiers.is_none() && at.is_some_and(over_plot) =>
                {
                    modifiers.shift = true;
                }
                _ => {}
            }
        }
    }
}

/// The colours plotted series take, in turn, from one of plotcore's palettes; by default
/// `safe`, solved for both a dark and a light ground and for colour-blind readers.
pub fn palette(name: &str, dark: bool) -> Vec<Rgba> {
    plotcore::palette(name, dark)
        .or_else(|| plotcore::palette(crate::settings::DEFAULT_PALETTE, dark))
        .or_else(|| plotcore::palette_names().first().and_then(|n| plotcore::palette(n, dark)))
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| vec![Rgba::new(0.0, 0.53, 0.8, 1.0), Rgba::new(0.7, 0.45, 0.0, 1.0)])
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, crate::settings::KEY, &self.settings);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.wheel_zooms_time(ctx, raw_input);
    }
}
