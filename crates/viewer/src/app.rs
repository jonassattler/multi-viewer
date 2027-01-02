//! The application: opened files, what is plotted, what is selected, and the frame that
//! draws the three panels around them.
//!
//! Panels do not change the state while they draw; they queue [`Action`]s, which are
//! applied once the frame is laid out. That keeps every change in one place, and lets the
//! self-test drive the app the same way a click does.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Color32, Ui};
use plotcore::Rgba;
use tsmodel::{
    Dataset, DatasetHandle, GroupId, Item, Metadata, SeriesInfo, TimeBaseId, TimeOverride, Unit,
};

use crate::advanced;
use crate::analysis::{
    self,
    layout::{is_here, is_table},
    AnalysisState,
};
use crate::carbon;
use crate::colourmap::ColourMap;
use crate::controls::{self, Controls};
use crate::export::ui::Of;
use crate::export::Export;
use crate::figure::Pin;
use crate::files::{
    self, attributes_job, dbc_job, open_job, pick_job, series_job, DbcApplied, DbcSource, FileId,
    FileKind, Jobs, Msg, OpenFile, Pick, Prepared, SeriesKey, Status,
};
use crate::geo::{map::MapState, maps::Maps, Channels, Geo, PathKey};
use crate::i18n;
use crate::kpi::{self, KpiState};
use crate::layout::{Dragged, GroupMode, ItemId, Target};
use crate::left_panel_settings;
use crate::locale_settings;
use crate::names::{Aliases, Named};
use crate::pane::PaneState;
use crate::plot_settings;
use crate::post::{self, MadeOf, Order, Post, ScriptKind};
use crate::settings::Settings;
use crate::sides::{Side, CHAT, FILES, INFO};
use crate::style::{LineStyle, Styled};
use crate::tab::Tab;
use crate::tr;
use crate::tree::TreeState;
use crate::units::{self, UnitConvert};
use crate::watermark::{self, Watermark};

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

/// What a file says about the group or the series that is selected, where it says more than is
/// read when it is opened.
pub struct Attributes {
    pub file: FileId,
    pub of: Item,
    /// None while they are being read.
    pub found: Option<Result<Metadata, String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Selection {
    #[default]
    None,
    File(FileId),
    Group(FileId, GroupId),
    Series(SeriesKey),
}

impl Selection {
    /// What it is of, as scripts take it.
    pub fn of(self) -> Option<MadeOf> {
        match self {
            Selection::None => None,
            Selection::File(file) => Some(MadeOf::File(file)),
            Selection::Group(file, group) => Some(MadeOf::Group(file, group)),
            Selection::Series(key) => Some(MadeOf::Series(key)),
        }
    }
}

pub enum Action {
    Open(Vec<PathBuf>),
    /// Have the chat open, with these pointed at in what is said next.
    AskAi(Vec<MadeOf>),
    OpenDialog,
    /// Empty the Recent menu.
    ForgetRecent,
    /// One of the tabs in the header.
    ShowTab(Tab),
    /// The channels that say where a file was at one of its times, or None to take them away;
    /// for the other times that had the same, or none, too.
    SetPosition(FileId, TimeBaseId, Option<Channels>, bool),
    Toggle(SeriesKey),
    Plot(SeriesKey),
    /// Plot every one of these not plotted yet, each on its own (Select All).
    PlotAll(Vec<SeriesKey>),
    Unplot(SeriesKey),
    PlotGroup(Vec<SeriesKey>, GroupMode),
    Select(Selection),
    /// A curve picked in a plot: the channel browser and the highlight follow.
    Pick(SeriesKey),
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
    Reopen(FileId, tsio::Layout),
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
    /// An alias for a file or a series; an empty one takes it away.
    SetAlias(Named, String),
    /// Ask for the alias of a file or a series.
    AliasDialog(Named),
    /// Open the dialog of *Detailed Post Processing*, with only scripts of a kind listed at first.
    DeriveDialog(MadeOf, Option<ScriptKind>),
    /// The same for several at once, of one kind.
    DeriveDialogFor(Vec<MadeOf>, Option<ScriptKind>),
    /// The same with a script picked, by its key.
    DeriveDialogWith(MadeOf, String),
    /// What a series' Plot Options set.
    SetStyle(SeriesKey, LineStyle),
    /// The colour a series or highlights are drawn in, or another than they have.
    SetColour(SeriesKey, LineColour),
    /// The colours of a series' values, and whether its plot is drawn in them.
    SetColourMap(SeriesKey, ColourMap),
    OtherColour(SeriesKey),
    /// Put series on the map, each beside the path it was recorded on; or take one off it.
    AddToMap(Vec<SeriesKey>),
    TakeOffMap(SeriesKey),
    /// The colour of a path on the map.
    SetPathColour(PathKey, LineColour),
    /// Have a script, by its key and as it is, make something of a series, and show it.
    AddResult(MadeOf, String),
    /// The same with its settings set.
    AddOrder(post::Order),
    /// List a result somewhere else in the tree.
    PlaceResult(FileId, post::place::Spot),
    /// Several of them, once it is said that so many are meant.
    AddOrders(Vec<post::Order>),
    /// Whether KPIs are made of all that is like what they are asked of.
    ToAll(bool),
    /// Remove the KPIs that were made of something.
    RemoveKpis(MadeOf),
    /// How a table of the KPIs tab is shown.
    SetView(ItemId, kpi::table::View),
    /// Set a setting of the script that made a result, or with None all to their defaults.
    SetResult(FileId, Option<(String, serde_json::Value)>),
    /// Make an analysis of these times.
    SetRange(FileId, post::Range),
    /// Show highlights where they are, or not.
    ShowHighlights(FileId, bool),
    /// Show highlights on every plot over time, or on those of their series alone.
    AttachHighlights(FileId, bool),
    /// Make a result again.
    RunResult(FileId),
    /// Take a result away, and what was made from it.
    RemoveResult(FileId),
    /// Read the scripts again and make anew what the changed ones made.
    ReloadScripts,
    /// Start Python afresh, and make every result anew.
    RestartPython,
    /// Stop the script that runs.
    StopScripts,
    /// Write the scripts that come with the viewer into the scripts folder.
    AddStandard,
    /// Show the scripts folder in the file manager.
    OpenScripts,
    /// Options ▸ Post Processing Settings.
    PostDialog,
    /// The same with this script shown, by its key.
    ReviewScript(String),
    /// Ask for a file or a folder for that dialog.
    PickPost(Pick),
    /// Ask for an image for the Watermarking dialog.
    PickWatermark,
    /// A menu of the scripts was opened: read them, if they are not those in the folder.
    WantScripts,
    FitAll,
    /// Give every plot the same height.
    Equalize,
    /// A cursor in every plot, or only in the one under the pointer.
    MultiCursor(bool),
    /// Keep a cursor where it is, and take away those in the plots of some series.
    Pin(Pin),
    Unpin(Vec<SeriesKey>),
    /// Put a picture of a plot or a group on the clipboard, or into a file.
    CopyPlot(ItemId),
    /// Write the values of a table as CSV.
    SaveCsv(ItemId),
    /// Say that something went to the clipboard.
    Copied(String),
    SavePlot(ItemId),
    /// Open the Export window for a plot or a group, or for all there are.
    Export(ItemId),
    /// The same three of all there are in the tab that is open.
    CopyAll,
    SaveAll,
    ExportAll,
    /// What is done to the pages of the Analysis tab.
    Page(analysis::Act),
    /// The same three of the map.
    CopyMap,
    SaveMap,
    ExportMap,
    /// Options ▸ Geospatial Settings: open it, ask for the file of a map to copy or to use where it
    /// is, add that, and rename, delete and show the maps there are.
    MapsDialog,
    PickMap(bool),
    AddMap(PathBuf, bool),
    RenameMap(i64, String),
    RemoveMap(i64),
    ClearMaps,
    ShowMap(Option<i64>),
    /// And in what colours, if it has none of its own.
    ColourMap(crate::geo::maps::Colours),
    /// Whether roads that are driven more than once are drawn as one.
    MergeRoads(bool),
    /// Whether what the plots show of a path is drawn over all the rest of it.
    SelectedOnTop(bool),
    /// Collapse the panel with the details of what is selected to its bar, or open it.
    CollapseInfo(bool),
    /// Open the AI Chat, or close it.
    ShowChat(bool),
    /// Set what the plots show of the time.
    SetWindow([f64; 2]),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    pub error: bool,
    /// When its card goes, in egui's time. None before it was seen, see [`crate::toasts`].
    pub until: Option<f64>,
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
    /// The pages of the Analysis tab.
    pub analysis: AnalysisState,
    /// The pages of the KPIs tab.
    pub kpi: KpiState,
    /// Which tab of the window is open.
    pub tab: Tab,
    /// Where series were recorded.
    pub geo: Geo,
    /// The map of that.
    pub map: MapState,
    /// The maps of the Earth that can be under it.
    pub maps: Maps,
    /// Where the right panel drew a series' parts last frame.
    pub inspector: crate::inspector::Drawn,
    /// How it, the files and the AI Chat share the window.
    pub sides: crate::sides::Sides,
    /// The AI: its connection and the chat with it.
    pub ai: crate::ai::Ai,
    /// What it counted of what is selected.
    pub counted: crate::inspector::Counted,
    /// Where the Options menu and the Units window drew their widgets, for the self-test.
    pub chrome: crate::chrome::Last,
    /// The Units dialog while it is open, and what was picked in it so far: nothing of it
    /// is in force until it is applied.
    pub units_draft: Option<units::UnitsSettings>,
    /// The Controls dialog while it is open, likewise.
    pub controls_draft: Option<Controls>,
    pub controls_showing: controls::Showing,
    /// And of Options ▸ Plot Settings.
    pub plot_settings_draft: Option<plot_settings::Draft>,
    pub left_panel_draft: Option<crate::settings::LeftPanel>,
    /// And of Options ▸ Table Settings: whether relative values are percentages.
    pub table_settings_draft: Option<bool>,
    pub locale_draft: Option<crate::locale_settings::Draft>,
    /// The window manager was asked to move or to resize the window, and takes the pointer for it.
    pub pointer_taken: bool,
    /// What is dropped onto the window, where winit does not say it.
    #[cfg(target_os = "linux")]
    pub drops: Option<crate::wayland::Drops>,
    /// The copy of the settings; None where they are not kept, as in a test.
    pub kept: Option<crate::settings::Kept>,
    frames: crate::crash::Frames,
    /// What is written in Options ▸ Advanced while it is open.
    pub advanced_draft: Option<advanced::Draft>,
    /// The search terms that were set there, ready to be searched with.
    pub terms: advanced::Terms,
    /// Whether Options ▸ About is open.
    pub about: bool,
    /// The Watermarking dialog while it is open: this is what is painted then, so that what is
    /// picked is seen. And the image that is painted.
    pub watermark_draft: Option<Watermark>,
    pub picture: watermark::Picture,
    /// The text of the watermark, as it is drawn.
    letters: (watermark::Letters, watermark::Tile),
    /// The post processing scripts and what they made of series.
    pub post: Post,
    /// What makes pictures of plots, and the window that says how they look.
    pub export: Export,
    pub selection: Selection,
    pub attributes: Option<Attributes>,
    /// What files and series were called by the user.
    pub aliases: Aliases,
    /// The dialog that asks for one, while it is open.
    pub alias_draft: Option<crate::tree::AliasDraft>,
    pub transforms: HashMap<SeriesKey, Transform>,
    /// Units assigned by hand to series the file left without one.
    pub unit_overrides: HashMap<SeriesKey, Unit>,
    /// "Convert to" set per series; a series not in here uses what the Units menu says.
    pub unit_picks: HashMap<SeriesKey, UnitConvert>,
    /// The unit being picked in the Issues for the series that is selected and has none.
    pub assign: Option<(SeriesKey, units::AssignDraft)>,
    /// Plot Options changed from a series' defaults.
    pub styles: HashMap<SeriesKey, Styled>,
    /// The colours of their values, for the series that were given some.
    pub colour_maps: HashMap<SeriesKey, ColourMap>,
    pub data: HashMap<SeriesKey, SeriesData>,
    /// The groups put before the names of plotted series that share theirs with another.
    within: HashMap<SeriesKey, String>,
    within_for: (u64, Vec<SeriesKey>),
    stamps: HashMap<SeriesKey, u64>,
    next_stamp: u64,
    wanted: Vec<SeriesKey>,
    /// Each series' place in the palette, kept so it keeps its colour.
    pub(crate) colours: HashMap<SeriesKey, LineColour>,
    next_colour: usize,
    /// The palette of the settings, for a light and a dark ground.
    palettes: [Vec<Rgba>; 2],
    /// What the Options menu sets.
    pub settings: Settings,
    /// The theme of the last frame, and how many pixels a point had in it.
    pub dark: bool,
    pub pixels_per_point: f32,
    pub notices: Vec<Notice>,
    /// The cards that say them, and what is being done.
    pub toasts: crate::toasts::Toasts,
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
        i18n::set(Settings::default().locale.into());
        App {
            files: Vec::new(),
            next_file: 1,
            jobs: Jobs::default(),
            tree: TreeState::default(),
            pane: PaneState::default(),
            analysis: AnalysisState::default(),
            kpi: KpiState::default(),
            tab: Tab::default(),
            geo: Geo::default(),
            map: MapState::default(),
            maps: Maps::default(),
            inspector: crate::inspector::Drawn::default(),
            sides: crate::sides::Sides::default(),
            ai: crate::ai::Ai::default(),
            counted: crate::inspector::Counted::default(),
            chrome: crate::chrome::Last::default(),
            units_draft: None,
            controls_draft: None,
            controls_showing: controls::Showing::default(),
            plot_settings_draft: None,
            left_panel_draft: None,
            table_settings_draft: None,
            locale_draft: None,
            pointer_taken: false,
            #[cfg(target_os = "linux")]
            drops: None,
            kept: None,
            frames: Default::default(),
            advanced_draft: None,
            terms: advanced::Terms::default(),
            about: false,
            watermark_draft: None,
            picture: watermark::Picture::default(),
            letters: Default::default(),
            post: Post::default(),
            export: Export::default(),
            selection: Selection::None,
            attributes: None,
            aliases: Aliases::default(),
            alias_draft: None,
            transforms: HashMap::new(),
            unit_overrides: HashMap::new(),
            unit_picks: HashMap::new(),
            assign: None,
            styles: HashMap::new(),
            colour_maps: HashMap::new(),
            data: HashMap::new(),
            within: HashMap::new(),
            within_for: (0, Vec::new()),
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
            pixels_per_point: 1.0,
            notices: Vec::new(),
            toasts: Default::default(),
            options: tsio::OpenOptions::default(),
            generation: 1,
            actions: Vec::new(),
        }
    }

    /// Take settings, as the Options menu or the last run left them.
    pub fn set_settings(&mut self, mut settings: Settings) {
        settings.controls = settings.controls.checked();
        settings.export = settings.export.checked();
        settings.lines = settings.lines.checked();
        settings.few_values = settings.few_values.min(files::DISTINCT_MOST);
        settings.left_panel.by = settings.left_panel.by.checked();
        // As the last run left them, or the dialog just now.
        if settings.left_panel.by != self.settings.left_panel.by {
            self.tree.view.arrange(settings.left_panel.by);
        }
        if settings.palette != self.settings.palette {
            self.palettes = [palette(&settings.palette, false), palette(&settings.palette, true)];
        }
        let drafts = settings.ai.folder != self.settings.ai.folder;
        // What it is called makes it no other one.
        let other_ai = match (&settings.ai.server, &self.settings.ai.server) {
            (Some(new), Some(old)) => !new.is(old),
            (new, old) => new.is_some() != old.is_some(),
        };
        let other_scripts = !settings.post.same_scripts(&self.settings.post) || drafts;
        if settings.terms != self.settings.terms {
            self.terms = settings.terms.read();
            self.options.time_names = self.terms.time.clone();
            // What was guessed by the others, and not set yet.
            self.geo.edits.clear();
        }
        let before = self.settings.locale;
        self.settings = settings;
        self.speak();
        // What is listed and drawn has texts and numbers in it.
        if self.settings.locale != before {
            self.generation += 1;
            let before = before.language.lang();
            self.rename_results(before);
            self.analysis.pages.renamed(before);
            self.kpi.pages.renamed(before);
        }
        if other_scripts {
            self.post_settings_changed();
        }
        if other_ai {
            self.ai.disconnect();
        }
    }

    /// Have this thread speak the language that is set, and write numbers as is set.
    fn speak(&self) {
        i18n::set(self.settings.locale.into());
    }

    /// Have the settings of the last run, which eframe kept or `kept` has a copy of, and keep them
    /// there from now on.
    pub fn take_settings(&mut self, mut kept: crate::settings::Kept, eframes: Option<String>) {
        use crate::settings::Found;
        let file = eframe::storage_dir("multi-viewer").map(|folder| folder.join("app.ron"));
        let written = file.and_then(|file| std::fs::metadata(file).ok()?.modified().ok());
        match kept.read(eframes, written) {
            Found::None => {}
            Found::Settings(settings) => self.set_settings(*settings),
            Found::Unread(aside) => {
                self.notify(tr!("chrome-settings-unread", path = aside.display()), true);
            }
        }
        kept.begin(&self.settings);
        self.kept = Some(kept);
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

    /// Whether a file that is open has its series in groups.
    pub fn has_groups(&self) -> bool {
        self.files.iter().any(|f| f.dataset.as_ref().is_some_and(|ds| ds.is_hierarchical()))
    }

    /// The dataset of a file, or of what a script made.
    pub fn dataset(&self, file: FileId) -> Option<&Arc<Dataset>> {
        match self.file(file) {
            Some(f) => f.dataset.as_ref(),
            None => self.result(file).map(|d| &d.dataset),
        }
    }

    /// What reads the samples of a file, or has those a script made.
    pub fn handle_of(&self, file: FileId) -> Option<Arc<DatasetHandle>> {
        match self.file(file) {
            Some(f) => f.handle.clone(),
            None => self.result(file).and_then(|d| d.handle.clone()),
        }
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

    /// How a series is drawn: as its Plot Options set it, else as its type and its values suggest.
    pub fn style(&self, key: SeriesKey) -> LineStyle {
        let usual = self.default_style(key);
        self.styles.get(&key).map_or(usual, |styled| styled.over(usual))
    }

    /// The same before its Plot Options are changed. Of what has not been read yet, nobody knows
    /// how many values it has.
    pub fn default_style(&self, key: SeriesKey) -> LineStyle {
        let dtype = self.info(key).map_or(tsmodel::DType::F64, |s| s.dtype);
        let distinct = self.samples_of(key).and_then(|p| p.distinct);
        let few = distinct.is_some_and(|n| n <= self.settings.few_values);
        LineStyle::default_for(dtype, few)
    }

    /// The samples of a series, if they are there.
    pub fn samples_of(&self, key: SeriesKey) -> Option<&Arc<Prepared>> {
        match self.data.get(&key) {
            Some(SeriesData::Ready(p)) => Some(p),
            _ => None,
        }
    }

    /// Draw a plot in the one colour its series was given, and not in a colour map.
    fn one_colour(&mut self, key: SeriesKey) {
        if let Some(map) = self.colour_maps.get_mut(&key) {
            map.in_plot = false;
        }
    }

    /// The colour a series is drawn in; given once and kept, so a series keeps its colour.
    pub fn colour(&mut self, key: SeriesKey) -> Rgba {
        if !self.colours.contains_key(&key) {
            // With many plotted every colour is taken anyway, and asking each of them for its own
            // once for each of them takes long.
            let few = self.coloured().nth(64).is_none();
            let next = self.next_colour;
            let next = if few { self.free_place(key, next) } else { next };
            self.next_colour = next + 1;
            self.colours.insert(key, LineColour::Place(next));
        }
        self.colour_rgba(key).unwrap_or(Rgba::new(0.0, 0.0, 0.0, 1.0))
    }

    /// Every series with a colour of the palette that is seen: in the plots over time, in those of
    /// the pages, and before the rows of tables. Some of them more than once.
    fn coloured(&self) -> impl Iterator<Item = SeriesKey> + '_ {
        let mut pages = self.analysis.pages.plotted();
        pages.extend(self.kpi_colours());
        let there = |key: &SeriesKey| self.pane.model.contains(*key);
        self.pane.model.plotted().chain(pages.into_iter().filter(move |key| !there(key)))
    }

    /// The first place of the palette from `from` on whose colour no other plotted series has,
    /// nor this one; if there is none, one that is at least another than this one's.
    fn free_place(&self, key: SeriesKey, from: usize) -> usize {
        let others = self.coloured().filter(|k| *k != key);
        let taken: Vec<Rgba> = others.filter_map(|k| self.colour_rgba(k)).collect();
        let own = self.colour_rgba(key);
        let another = |i: &usize| Some(self.palette_colour(*i)) != own;
        let n = self.palettes[usize::from(self.dark)].len();
        let mut places = (from..from + n).filter(another);
        // What is highlighted of it already is to be seen on it.
        let marks = self.marks().filter(|d| d.source.series() == Some(key));
        let marks: Vec<[Color32; 2]> = marks.filter_map(|d| self.in_themes(d.key())).collect();
        let of =
            |i: usize| [false, true].map(|d| plotcore_egui::colour(self.palette_colour_in(i, d)));
        let mut free = places.clone().filter(|i| !taken.contains(&self.palette_colour(*i)));
        let clear = free.clone().find(|i| !marks.iter().any(|mark| alike(*mark, of(*i))));
        clear.or_else(|| free.next()).or_else(|| places.next()).unwrap_or(from)
    }

    /// The highlights there are, shown or not.
    fn marks(&self) -> impl Iterator<Item = &post::Derived> {
        self.post.results.iter().filter(|d| d.kind == ScriptKind::Highlight)
    }

    /// Give all highlights a colour that have none: once, and they keep it, as series do.
    fn colour_marks(&mut self) {
        let new = self.marks().map(|d| d.key()).filter(|key| !self.colours.contains_key(key));
        for key in new.collect::<Vec<_>>() {
            let place = self.free_mark(key, 0);
            self.colours.insert(key, LineColour::Mark(place));
        }
    }

    /// The first of the highlights' colours from `from` on that these do not have, that can be told
    /// from the line and the path they are on, and that the fewest others have.
    fn free_mark(&self, key: SeriesKey, from: usize) -> usize {
        let n = carbon::MARKS;
        let own = self.colours.get(&key).copied();
        let mut had = vec![0; n];
        // One that has none of its own to show takes none from the others.
        let shows = |d: &&post::Derived| d.colours().is_empty() || d.colours().contains(&None);
        for d in self.marks().filter(|d| d.key() != key).filter(shows) {
            if let Some(LineColour::Mark(i)) = self.colours.get(&d.key()) {
                had[i % n] += 1;
            }
        }
        let source = self.result(key.file).and_then(|d| d.source.series());
        let line = source.and_then(|source| self.in_themes(source));
        let path = source.and_then(|source| self.path_of(source));
        let path = path.map(|path| [false, true].map(|dark| self.geo.colour(&path, dark)));
        let on: Vec<[Color32; 2]> = line.into_iter().chain(path).collect();
        let on_it = |i: usize| {
            let ink = carbon::HIGHLIGHTS.map(|marks| marks[i].ink);
            on.iter().any(|on| alike(*on, ink))
        };
        let places = (from..from + n).map(|i| i % n);
        let others = places.filter(|&i| own != Some(LineColour::Mark(i)));
        others.min_by_key(|&i| (on_it(i), had[i])).unwrap_or(0)
    }

    /// What highlights are drawn in on a light ground and on a dark one, but for those that have a
    /// colour from their script.
    pub(crate) fn mark_looks(&self, key: SeriesKey) -> [carbon::Mark; 2] {
        let colour = self.colours.get(&key).copied().unwrap_or(LineColour::Mark(0));
        [false, true].map(|dark| colour.mark(dark))
    }

    /// Whether a series has values of its own, which what a highlight or a KPI script makes has not.
    pub fn has_values(&self, key: SeriesKey) -> bool {
        self.result(key.file).is_none_or(|d| d.kind.has_values())
    }

    /// Whether the colours of these are what their script says, and nobody else's to choose.
    pub fn coloured_by_script(&self, key: SeriesKey) -> bool {
        self.result(key.file).is_some_and(|d| !d.colours().is_empty())
    }

    /// The colours that these highlights are drawn in as their script says, each once; none where it
    /// leaves that to the viewer.
    pub fn script_colours(&self, key: SeriesKey, dark: bool) -> Vec<Color32> {
        let all = self.result(key.file).map_or(&[][..], |d| d.colours());
        let own = self.mark_looks(key)[usize::from(dark)];
        all.iter().map(|colour| colour.map_or(own, |colour| colour.mark(dark)).ink).collect()
    }

    /// The colour of a series that has one, on a light ground and on a dark one.
    fn in_themes(&self, key: SeriesKey) -> Option<[Color32; 2]> {
        self.colours.contains_key(&key).then(|| [false, true].map(|dark| self.colour_in(key, dark)))
    }

    /// The colours a series or highlights can have, by name.
    pub fn choices_for(&self, key: SeriesKey) -> Vec<(String, LineColour, Color32)> {
        if self.kind_of(key) != ScriptKind::Highlight {
            return self.colour_choices();
        }
        let one = |(i, name): (usize, &str)| {
            let colour = LineColour::Mark(i);
            (carbon::highlight_name(name).to_owned(), colour, colour.mark(self.dark).ink)
        };
        carbon::HIGHLIGHT_NAMES.into_iter().enumerate().map(one).collect()
    }

    /// The colours there are to choose from, those of the palette that is set, by name: Carbon's,
    /// and for the others what they are.
    pub fn colour_choices(&self) -> Vec<(String, LineColour, Color32)> {
        let dark = usize::from(self.dark);
        let places = self.palettes[dark].iter().map(|c| plotcore_egui::colour(*c)).enumerate();
        let carbons = places.clone().map(|(_, c)| c).eq(crate::carbon::CATEGORICAL[dark]);
        places
            .map(|(i, c)| {
                let name = match carbons {
                    true => crate::carbon::colour_name(crate::carbon::CATEGORICAL_NAMES[dark][i]),
                    false => format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b()),
                };
                (name, LineColour::Place(i), c)
            })
            .collect()
    }

    fn palette_colour(&self, index: usize) -> Rgba {
        self.palette_colour_in(index, self.dark)
    }

    pub(crate) fn palette_colour_in(&self, index: usize, dark: bool) -> Rgba {
        let palette = &self.palettes[usize::from(dark)];
        palette[index % palette.len()]
    }

    pub fn colour_of(&self, key: SeriesKey) -> Option<Color32> {
        self.colour_rgba(key).map(plotcore_egui::colour)
    }

    /// A series' colour, as the current theme draws it: plotcore's palettes differ on dark
    /// and light grounds.
    pub fn colour_rgba(&self, key: SeriesKey) -> Option<Rgba> {
        self.rgba_in(key, self.dark)
    }

    /// A series' colour on a dark ground or a light one, whatever the theme is.
    pub fn colour_in(&self, key: SeriesKey, dark: bool) -> Color32 {
        let none = crate::carbon::tokens(dark).text_primary;
        self.rgba_in(key, dark).map_or(none, plotcore_egui::colour)
    }

    fn rgba_in(&self, key: SeriesKey, dark: bool) -> Option<Rgba> {
        self.colours.get(&key).map(|c| match *c {
            LineColour::Place(i) => self.palette_colour_in(i, dark),
            LineColour::Mark(_) => {
                crate::figure::rgba(self.mark_looks(key)[usize::from(dark)].ink, 1.0)
            }
            LineColour::Custom(c) => crate::figure::rgba(c, 1.0),
        })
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
        // What was made from a file's series moves with it.
        for d in &self.post.results {
            if let Some(&offset) = out.get(&d.source.file()) {
                out.insert(d.id, offset);
            }
        }
        out
    }

    pub fn notify(&mut self, text: impl Into<String>, error: bool) {
        let text = crate::text::quoted(text.into());
        if error {
            eprintln!("multi-viewer: {text}");
        }
        self.notices.push(Notice { text, error, until: None });
        if self.notices.len() > 50 {
            self.notices.remove(0);
        }
    }

    // --- opening -------------------------------------------------------------------------

    pub fn open(&mut self, path: PathBuf) -> FileId {
        if let Some(f) = self.files.iter().find(|f| f.path == path) {
            let id = f.id;
            let name = f.name();
            let locale = self.settings.locale.into();
            self.notify(i18n::with(locale, || tr!("chrome-notice-open", file = name)), false);
            return id;
        }
        let id = self.new_id();
        let options = self.options.clone();
        let file = OpenFile::new(id, path.clone(), options.clone());
        open_job(&self.jobs, id, path, options, file.progress.clone());
        self.files.push(file);
        self.generation += 1;
        id
    }

    /// The next id of a file, or of what a script makes.
    pub(crate) fn new_id(&mut self) -> FileId {
        let id = self.next_file;
        self.next_file += 1;
        id
    }

    /// Forget everything there is of the series of these files and results: their plots and
    /// what was set for them, and the results themselves.
    pub(crate) fn forget(&mut self, ids: &HashSet<FileId>) {
        for &id in ids {
            self.pane.model.remove_file(id);
            self.analysis.pages.remove_file(id);
            self.kpi.pages.remove_file(id);
        }
        let stays = |k: &SeriesKey| !ids.contains(&k.file);
        self.data.retain(|k, _| stays(k));
        self.aliases.retain(|what| match what {
            // A file that is read anew is the same one.
            Named::File(_) => true,
            Named::Series(k) => stays(&k),
        });
        self.transforms.retain(|k, _| stays(k));
        self.unit_overrides.retain(|k, _| stays(k));
        self.unit_picks.retain(|k, _| stays(k));
        self.styles.retain(|k, _| stays(k));
        self.colour_maps.retain(|k, _| stays(k));
        self.geo.forget(ids);
        self.stamps.retain(|k, _| stays(k));
        self.colours.retain(|k, _| stays(k));
        if self.assign.as_ref().is_some_and(|(k, _)| !stays(k)) {
            self.assign = None;
        }
        self.tree.forget(ids);
        if match self.selection {
            Selection::Group(f, _) => ids.contains(&f),
            Selection::Series(k) => !stays(&k),
            Selection::File(_) | Selection::None => false,
        } {
            self.selection = Selection::None;
        }
        let results = std::mem::take(&mut self.post.results).into_iter();
        let (gone, stay): (Vec<_>, Vec<_>) = results.partition(|d| ids.contains(&d.id));
        self.post.results = stay;
        let_go(gone);
        self.generation += 1;
    }

    fn close(&mut self, id: FileId) {
        self.forget(&self.with_results(id));
        self.aliases.set(Named::File(id), String::new());
        if let Some(at) = self.files.iter().position(|f| f.id == id) {
            // Its cache goes when the last plot of it has let go of its samples too.
            let_go(self.files.remove(at));
        }
        if self.selection == Selection::File(id) {
            self.selection = Selection::None;
        }
        self.tree.filters.file = self.tree.filters.file.filter(|&file| file != id);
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
                        f.handle = Some(opened.handle);
                        f.embedded_dbcs = opened
                            .embedded_dbcs
                            .into_iter()
                            .map(|(n, b)| (n, Arc::new(b)))
                            .collect();
                        f.has_can = opened.has_can;
                        f.status = Status::Ready;
                        f.refresh();
                        let warnings = f.dataset.as_ref().map_or(0, |d| d.warnings.len());
                        let name = f.name();
                        // Where it is, wherever the viewer is started next.
                        let path = std::path::absolute(&f.path).unwrap_or_else(|_| f.path.clone());
                        let kind = f.format().unwrap_or(FileKind::Other);
                        self.settings.opened(&path, kind);
                        if let Some(ds) = self.dataset(file).cloned() {
                            self.aliases.of_file(file, &ds.series);
                        }
                        if warnings > 0 {
                            self.notify(
                                tr!("chrome-notice-warnings", name = name, warnings = warnings),
                                false,
                            );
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
                    self.notify(tr!("chrome-notice-unread", name = name, n = n), true);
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
            Msg::Path { key, stamp, result } => self.path_made(key, stamp, result),
            Msg::Attributes { file, of, result } => {
                if let Some(a) = &mut self.attributes {
                    if (a.file, a.of) == (file, of) {
                        a.found = Some(result);
                    }
                }
            }
            Msg::Dbc { file, name, result } => {
                let Some(f) = self.file_mut(file) else { return };
                f.dbc_busy = false;
                match result {
                    Ok(report) => {
                        f.refresh();
                        let text = tr!(
                            "chrome-notice-decoded",
                            name = name,
                            signals = report.signals,
                            messages = report.messages,
                            frames = report.frames_decoded
                        );
                        f.dbcs.push(DbcApplied { name, report });
                        self.notify(text, false);
                    }
                    Err(e) => self.notify(format!("{name}: {e}"), true),
                }
                self.generation += 1;
            }
            Msg::Scripts { stamp, result } => self.scripts_read(stamp, result),
            Msg::Post { id, stamp, result } => self.made(id, Some(stamp), result),
            Msg::Python { python, result } => {
                if let Some(draft) = &mut self.post.draft {
                    draft.checked(&python, result);
                }
            }
            Msg::Watermark { path, result } => {
                let failure = self.picture.read(&path, result);
                // The dialog says it itself.
                if let Some(why) = failure.filter(|_| self.watermark_draft.is_none()) {
                    self.notify(tr!("chrome-notice-watermark", path = path, why = why), true);
                }
            }
            Msg::Export(done) => self.exported(done),
            Msg::Maps(done) => self.maps_done(done),
            Msg::Ai(done) => self.ai_done(done),
            Msg::NoDialog => self.notify(tr!("chrome-no-dialog").to_owned(), true),
            Msg::Picked { paths, purpose } => {
                for p in paths {
                    let name = p
                        .file_name()
                        .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into());
                    match purpose {
                        Pick::Open => {
                            self.open(p);
                        }
                        Pick::Dbc(file) => {
                            self.act(Action::ApplyDbc(file, name, DbcSource::Path(p)));
                        }
                        Pick::DbcAll => self.act(Action::ApplyDbcAll(name, DbcSource::Path(p))),
                        Pick::Interpreter | Pick::Environment | Pick::Scripts => {
                            if let Some(draft) = &mut self.post.draft {
                                draft.picked(purpose, &p);
                            }
                        }
                        Pick::Map { copy } => self.act(Action::AddMap(p, copy)),
                        Pick::Watermark => {
                            if let Some(draft) = &mut self.watermark_draft {
                                draft.image = p.display().to_string();
                            }
                        }
                    }
                }
            }
        }
    }

    // --- series data ---------------------------------------------------------------------

    /// Make sure the samples of a plotted series are there or on their way.
    fn want(&mut self, key: SeriesKey) {
        // What a script makes is not there yet, or not to be had.
        if let Some(d) = self.result(key.file).filter(|d| d.handle.is_none()) {
            let state = match &d.failure {
                Some(failure) if !d.busy() => SeriesData::Failed(failure.text.clone()),
                _ => SeriesData::Loading,
            };
            self.data.insert(key, state);
            return;
        }
        match self.data.get(&key) {
            Some(SeriesData::Ready(_) | SeriesData::Loading) => return,
            // What a file could not give once it is not asked for in every frame: only when it
            // is plotted anew. What a script makes may be there by now.
            Some(SeriesData::Failed(_)) if self.file(key.file).is_some() => return,
            _ => {}
        }
        self.request(key, true);
    }

    /// Read a series (again); `show_loading` replaces what is drawn by a spinner meanwhile.
    pub(crate) fn request(&mut self, key: SeriesKey, show_loading: bool) {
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
            match self.handle_of(file) {
                Some(handle) => series_job(&self.jobs, handle, file, wanted),
                None => {
                    for (id, _) in wanted {
                        let key = SeriesKey { file, series: id };
                        self.data
                            .insert(key, SeriesData::Failed(tr!("chrome-notice-not-open").into()));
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
        self.make_results();
        // Whatever is plotted needs its samples, and what is on the map.
        let shown = self.drawn_series();
        for &key in &shown {
            self.want(key);
        }
        for key in self.coloured().collect::<Vec<_>>() {
            self.colour(key);
        }
        self.colour_marks();
        // What is neither any more lets go of its copy for plotting (the file's cache keeps the
        // samples).
        self.data.retain(|k, _| shown.contains(k));
        self.stamps.retain(|k, _| shown.contains(k));
        self.flush_wanted();
        self.want_paths(&shown);
        if self.within_for.0 != self.generation || self.within_for.1 != shown {
            self.within = self.groups_of_namesakes(&shown);
            self.within_for = (self.generation, shown);
        }
        self.want_attributes();
    }

    /// Have the attributes of what is selected read, if its file reads them one by one.
    fn want_attributes(&mut self) {
        let (file, of) = match self.selection {
            Selection::Group(file, group) => (file, Item::Group(group)),
            Selection::Series(key) => (key.file, Item::Series(key.series)),
            Selection::File(_) | Selection::None => {
                self.attributes = None;
                return;
            }
        };
        if self.attributes.as_ref().is_some_and(|a| (a.file, a.of) == (file, of)) {
            return;
        }
        self.attributes = None;
        let Some(f) = self.file(file).filter(|f| f.format() == Some(FileKind::Hdf5)) else {
            return;
        };
        if let Some(handle) = f.handle.clone() {
            attributes_job(&self.jobs, handle, file, of);
            self.attributes = Some(Attributes { file, of, found: None });
        }
    }

    /// The attributes of a group or a series, if it is selected and has any of its own.
    pub fn attributes_of(&self, file: FileId, of: Item) -> Option<&Attributes> {
        self.attributes.as_ref().filter(|a| (a.file, a.of) == (file, of))
    }

    /// The groups that tell a series that is shown from another of its name.
    pub(crate) fn groups_before(&self, key: SeriesKey) -> Option<&str> {
        self.within.get(&key).map(String::as_str)
    }

    /// For the series of `keys` that share their name, the groups they are in: as many, from
    /// the innermost out, as it takes to tell them apart.
    fn groups_of_namesakes(&self, keys: &[SeriesKey]) -> HashMap<SeriesKey, String> {
        let mut by_name: HashMap<&str, Vec<SeriesKey>> = HashMap::new();
        for &key in keys {
            if let Some(info) = self.info(key) {
                by_name.entry(&info.name).or_default().push(key);
            }
        }
        let mut out = HashMap::new();
        for (_, keys) in by_name.into_iter().filter(|(_, keys)| keys.len() > 1) {
            // What a script made is in the group of what it was made from.
            let paths: Vec<Vec<&str>> =
                keys.iter().map(|&key| self.groups_of(key.into())).collect();
            let levels = levels_apart(&paths);
            for (key, path) in keys.into_iter().zip(&paths) {
                let path = &path[path.len().saturating_sub(levels)..];
                if !path.is_empty() {
                    out.insert(key, path.join(" › "));
                }
            }
        }
        out
    }

    /// Whether a series can be drawn over time, in the plots and on the map: it is of numbers,
    /// and no analysis.
    pub(crate) fn plottable(&self, key: SeriesKey) -> bool {
        self.kind_of(key) == ScriptKind::TimeSeries
            && self.info(key).is_some_and(|s| s.dtype.is_plottable())
    }

    /// Do what was asked for. What that makes and says is the user's, and in their language, also
    /// where it is a tool of the AI that asks, which is told of it in English.
    pub(crate) fn apply(&mut self, action: Action) {
        i18n::with(self.settings.locale.into(), || self.applied(action));
    }

    fn applied(&mut self, action: Action) {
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
            Action::ForgetRecent => self.settings.recent.clear(),
            Action::ShowTab(tab) => self.tab = tab,
            Action::SetPosition(file, time, channels, others) => {
                self.set_position(file, time, channels, others);
            }
            Action::Page(act) if self.on_kpis() => self.act_on_tables(act),
            Action::Page(act) => self.act_on_page(act),
            Action::SetView(id, view) => _ = self.kpi.views.insert(id, view),
            Action::RemoveKpis(source) => self.remove_kpis(source),
            Action::ToAll(yes) => self.post.to_all = yes,
            Action::AddOrders(orders) => {
                if orders.len() > crate::tree::SELECT_ALL_ASK {
                    self.tree.confirm = Some(crate::tree::Confirm::Add(orders));
                } else {
                    for order in orders {
                        self.apply(Action::AddOrder(order));
                    }
                }
            }
            Action::Toggle(key) if self.on_a_page() => match self.is_plotted(key) {
                true => self.analysis.pages.remove(key),
                false => self.plot_here(key),
            },
            Action::Plot(key) if self.on_a_page() => self.plot_here(key),
            Action::PlotAll(keys) if self.on_a_page() => {
                for key in keys {
                    self.plot_here(key);
                }
            }
            Action::Unplot(key) if self.on_a_page() => self.analysis.pages.remove(key),
            Action::PlotGroup(keys, mode) if self.on_a_page() => self.group_here(&keys, mode),
            Action::RemoveAll if self.on_a_page() => self.clear_page(),
            Action::RemoveAll if self.on_kpis() => self.clear_tables(),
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
            Action::Pick(key) => {
                self.tree.chosen.clear();
                self.tree.chosen.insert(key);
                self.tree.anchor = Some(key);
                self.tree.marked_group = None;
                self.pane.reveal = self.pane.model.item_of(key).or(self.pane.reveal);
                self.selection = Selection::Series(key);
            }
            Action::RemoveAll => {
                self.pane.model.clear();
                self.geo.take_off(|_| true);
            }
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
                    self.notify(tr!("chrome-notice-dbc-everywhere", name = name), false);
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
                        self.samples_changed();
                        // Every series on that time base that is shown is read again.
                        let ds = handle.dataset();
                        let again: Vec<SeriesKey> = self
                            .shown_series()
                            .into_iter()
                            .filter(|k| {
                                k.file == file
                                    && ds.series(k.series).is_some_and(|s| s.time_base == tb)
                            })
                            .collect();
                        for key in again {
                            self.request(key, false);
                        }
                        self.spoil_results(|k| {
                            k.file == file && ds.series(k.series).is_some_and(|s| s.time_base == tb)
                        });
                        self.generation += 1;
                    }
                    Err(e) => self.notify(e.to_string(), true),
                }
            }
            Action::Reopen(file, layout) => {
                let Some(f) = self.file_mut(file) else { return };
                let path = f.path.clone();
                let mut options = f.options.clone();
                options.layout = layout;
                // The series are new: what was plotted of the file goes, and what was made of
                // them.
                *f = OpenFile::new(file, path.clone(), options.clone());
                let progress = f.progress.clone();
                let selected = self.selection;
                self.samples_changed();
                self.forget(&self.with_results(file));
                if self.selection != selected {
                    self.selection = Selection::File(file);
                }
                open_job(&self.jobs, file, path, options, progress);
            }
            Action::Drop(dragged, target) => {
                let keys = self.tree.dropped(dragged);
                if !keys.is_empty() {
                    let mut at = match target {
                        Target::Insert(at) => Some(at),
                        Target::Join(_) | Target::JoinPlot(_) | Target::JoinAxis { .. } => None,
                    };
                    let mut revealed = None;
                    let mut axis_target = target;
                    for key in keys {
                        if !self.plottable(key) {
                            continue;
                        }
                        let one = match (axis_target, at) {
                            (Target::Insert(_), Some(i)) => Target::Insert(i),
                            _ => axis_target,
                        };
                        if self.pane.model.drop(
                            Dragged::Series(key),
                            one,
                            self.settings.grouped.over_time,
                        ) {
                            revealed = self.pane.model.item_of(key).or(revealed);
                            if let Some(i) = at.as_mut() {
                                *i += 1;
                            }
                            if let Target::JoinAxis { item, side, .. } = axis_target {
                                if side != crate::layout::AxisSide::Middle {
                                    axis_target = Target::JoinAxis {
                                        item,
                                        onto: Some(key),
                                        side: crate::layout::AxisSide::Middle,
                                    };
                                }
                            }
                        }
                    }
                    self.pane.reveal = revealed;
                    return;
                }
                if self.pane.model.drop(dragged, target, self.settings.grouped.over_time) {
                    self.pane.reveal = match dragged {
                        Dragged::Series(k) | Dragged::Member(_, k) | Dragged::Axis(_, k) => {
                            self.pane.model.item_of(k)
                        }
                        Dragged::Item(id) => self.pane.model.item(id).map(|i| i.id),
                    };
                }
            }
            Action::RemoveItem(id) if is_table(id) => self.remove_table(id),
            Action::RemoveItem(id) if is_here(id) => self.analysis.pages.remove_item(id),
            Action::Ungroup(id) if is_here(id) => self.ungroup_here(id),
            Action::Detach(id, key) if is_here(id) => self.detach_here(id, key),
            Action::SetMode(id, mode) if is_here(id) => {
                self.analysis.pages.arrange(id, crate::layout::Arrangement::like(mode));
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
                    item.set_mode(mode);
                }
            }
            // What has no values has nothing that could be moved, converted or be in a unit.
            Action::SetTransform(key, _)
            | Action::SetConvert(key, _)
            | Action::SetUnit(key, Some(_))
                if !self.has_values(key) => {}
            Action::SetTransform(key, t) => {
                if t.is_identity() {
                    self.transforms.remove(&key);
                } else {
                    self.transforms.insert(key, t);
                }
                self.series_moved(key.file);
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
                // A script is told the unit.
                self.spoil_results(|k| k == key);
            }
            Action::SetAlias(what, alias) => self.aliases.set(what, alias),
            Action::DeriveDialog(source, kind) => {
                self.apply(Action::DeriveDialogFor(vec![source], kind));
            }
            Action::DeriveDialogFor(sources, kind) => {
                self.want_scripts();
                // In the tab of the KPIs these are what is looked for.
                let kind = kind.or(self.on_kpis().then_some(ScriptKind::Kpi));
                let kinds: Vec<ScriptKind> = kind.into_iter().collect();
                self.post.derive = post::derive::Derive::of(sources, &kinds);
            }
            Action::DeriveDialogWith(source, script) => {
                self.apply(Action::DeriveDialogFor(vec![source], None));
                if let Some(derive) = &mut self.post.derive {
                    derive.browse.pick(script);
                }
            }
            Action::AliasDialog(what) => {
                let alias = self.aliases.of(what).unwrap_or_default().to_owned();
                self.alias_draft = Some(crate::tree::AliasDraft::new(what, alias));
            }
            Action::SetStyle(key, style) => {
                let usual = self.default_style(key);
                if style == usual {
                    self.styles.remove(&key);
                } else {
                    self.styles.insert(key, Styled::new(style, usual));
                }
            }
            // What a script says of its highlights is so.
            Action::SetColour(key, _) | Action::OtherColour(key)
                if self.coloured_by_script(key) => {}
            Action::SetColour(key, colour) => {
                self.colours.insert(key, colour);
                self.one_colour(key);
            }
            Action::SetColourMap(key, map) => {
                if map == ColourMap::default() {
                    self.colour_maps.remove(&key);
                } else {
                    self.colour_maps.insert(key, map);
                }
            }
            Action::OtherColour(key) if self.kind_of(key) == ScriptKind::Highlight => {
                let from = match self.colours.get(&key) {
                    Some(LineColour::Mark(i)) => i + 1,
                    _ => 0,
                };
                let place = self.free_mark(key, from);
                self.colours.insert(key, LineColour::Mark(place));
            }
            Action::OtherColour(key) => {
                // From the one it has on, so that one after the other comes up.
                let from = match self.colours.get(&key) {
                    Some(LineColour::Place(i)) => i + 1,
                    _ => self.next_colour,
                };
                let place = self.free_place(key, from);
                let place = place % self.palettes[usize::from(self.dark)].len();
                self.colours.insert(key, LineColour::Place(place));
                self.one_colour(key);
            }
            Action::AddToMap(keys) => {
                for key in keys {
                    if self.plottable(key) {
                        self.put_on_map(key);
                    }
                }
            }
            Action::TakeOffMap(key) => self.geo.take_off(|k| k == key),
            Action::SetPathColour(path, colour) => self.geo.set_colour(&path, colour),
            Action::FitAll if self.on_a_page() => self.analysis.fit_all(),
            Action::Equalize if self.on_a_page() => self.analysis.pages.active_mut().equalize(),
            Action::Equalize if self.on_kpis() => self.kpi.pages.active_mut().equalize(),
            Action::FitAll => self.pane.fit_all(),
            Action::Equalize => self.pane.equalize(),
            Action::MultiCursor(on) => self.settings.multi_cursor = on,
            Action::Pin(pin) => {
                if !self.pane.pins.contains(&pin) {
                    self.pane.pins.push(pin);
                }
            }
            Action::Unpin(of) => {
                self.pane.pins.retain(|p| !p.everywhere && !of.contains(&p.key));
            }
            Action::SaveCsv(item) => self.save_csv(item),
            Action::Copied(what) => self.notify(what, false),
            Action::AskAi(about) => self.ask_ai(about),
            Action::CopyPlot(item) => self.copy_plot(item, self.pixels_per_point),
            Action::SavePlot(item) => self.save_plot(item, self.pixels_per_point),
            Action::Export(item) => self.open_export(Of::Plot(item)),
            Action::CopyAll => self.copy_all(self.pixels_per_point),
            Action::SaveAll => self.save_all(self.pixels_per_point),
            Action::ExportAll if self.on_a_page() || self.on_kpis() => self.open_export(Of::Page),
            Action::ExportAll => self.open_export(Of::All),
            Action::CopyMap => self.copy_map(self.pixels_per_point),
            Action::SaveMap => self.save_map(self.pixels_per_point),
            Action::ExportMap => self.open_export(Of::Map),
            Action::CollapseInfo(yes) => {
                if let Some(yes) = self.sides.collapse(yes, self.settings.chat_open) {
                    self.settings.info_collapsed = yes;
                }
            }
            Action::ShowChat(yes) => self.settings.chat_open = yes,
            Action::SetWindow([from, to]) => {
                if from.is_finite() && to.is_finite() && from < to {
                    self.pane.x_view = Some([from, to]);
                    self.pane.x_follow = false;
                }
            }
            Action::MapsDialog => self.open_maps(),
            Action::PickMap(copy) => pick_job(&self.jobs, Pick::Map { copy }, None),
            Action::AddMap(path, copy) => self.add_map(&path, copy),
            Action::RenameMap(id, name) => self.rename_map(id, name),
            Action::RemoveMap(id) => self.remove_maps(Some(id)),
            Action::ClearMaps => self.remove_maps(None),
            Action::ShowMap(id) => self.settings.map = id,
            Action::ColourMap(colours) => self.settings.map_colours = colours,
            Action::MergeRoads(merge) => self.settings.merge_roads = merge,
            Action::SelectedOnTop(on_top) => self.settings.selected_on_top = on_top,
            Action::WantScripts => self.want_scripts(),
            Action::AddResult(source, script) => {
                self.apply(Action::AddOrder(Order::new(source, &script)));
            }
            Action::PlaceResult(id, spot) => self.place_result(id, spot),
            Action::AddOrder(order) => {
                let source = order.source;
                let Some(key) = self.add_result(order) else { return };
                // What is not over time is drawn where that can be.
                match self.kind_of(key) {
                    ScriptKind::Analysis => self.tab = Tab::Analysis,
                    ScriptKind::Kpi => {
                        self.tab = Tab::Kpi;
                        self.place_kpis(key);
                        return;
                    }
                    ScriptKind::TimeSeries | ScriptKind::Highlight => {}
                }
                match self.on_a_page() {
                    true => self.plot_here(key),
                    false if self.plottable(key) => {
                        let below = source.series().unwrap_or(key);
                        self.pane.reveal = Some(self.pane.model.add_below(key, below));
                    }
                    false => {}
                }
            }
            Action::SetResult(id, change) => self.set_result(id, change),
            Action::SetRange(id, range) => self.set_range(id, range),
            Action::ShowHighlights(id, yes) => self.show_highlights(id, yes),
            Action::AttachHighlights(id, yes) => self.attach_highlights(id, yes),
            Action::RunResult(id) => self.run_result(id),
            Action::RemoveResult(id) => {
                if self.result(id).is_some() {
                    self.forget(&self.with_results(id));
                }
            }
            Action::ReloadScripts => self.reload_scripts(),
            Action::RestartPython => self.restart_python(),
            Action::StopScripts => self.stop_scripts(),
            Action::AddStandard => {
                let folder = self.settings.post.folder();
                match post::add_standard(&folder) {
                    Ok(()) => self.read_scripts(),
                    Err(e) => self.notify(format!("{}: {e}", folder.display()), true),
                }
            }
            Action::OpenScripts => {
                if let Err(e) = post::open_folder(&self.settings.post.folder()) {
                    self.notify(e, true);
                }
            }
            Action::PostDialog => {
                self.want_scripts();
                self.post.draft = Some(post::ui::Draft::new(&self.settings.post));
            }
            Action::ReviewScript(key) => {
                self.want_scripts();
                self.post.draft = Some(post::ui::Draft::of_script(&self.settings.post, &key));
            }
            Action::PickPost(purpose) => {
                let start = self.post.draft.as_ref().and_then(|d| d.start(purpose));
                pick_job(&self.jobs, purpose, start.as_deref());
            }
            Action::PickWatermark => {
                let image = self.watermark_draft.as_ref().map(|d| PathBuf::from(d.image.trim()));
                let start = image.as_deref().and_then(Path::parent).filter(|p| p.is_dir());
                pick_job(&self.jobs, Pick::Watermark, start);
            }
        }
    }

    // --- the frame ---------------------------------------------------------------------

    /// One frame: take what the jobs found, draw, then apply what the user did.
    pub fn draw(&mut self, ui: &mut Ui) {
        self.speak();
        crate::carbon::install(ui.ctx());
        let theme = self.settings.theme.preference();
        if ui.ctx().options(|o| o.theme_preference) != theme {
            ui.ctx().set_theme(theme);
        }
        self.dark = ui.visuals().dark_mode;
        self.pixels_per_point = ui.ctx().pixels_per_point();
        controls::hear_x(ui.ctx());
        self.post.last = post::ui::Last::default();
        self.poll();
        self.ai_work(ui.ctx());
        if self.jobs.dialogs().is_open() {
            crate::dialogs::hold_input(ui);
        }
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
        let frame = |x: f32, bottom: f32| {
            let margin =
                egui::Margin { left: x as i8, right: x as i8, top: 0, bottom: bottom as i8 };
            egui::Frame::new().fill(t.background).inner_margin(margin)
        };
        egui::Panel::top("toolbar")
            .frame(egui::Frame::new().fill(crate::carbon::header::BACKGROUND))
            .exact_size(crate::carbon::header::HEIGHT)
            .show_separator_line(false)
            .show(ui, |ui| crate::chrome::top_bar(ui, self));
        // The plots and the details start at the same height with a line as tall as HEAD_H.
        let (collapsed, chat) = (self.settings.info_collapsed, self.settings.chat_open);
        self.sides.share(ui, collapsed, chat);
        let sides = self.sides;
        // Each is as wide as it was left when it is open again.
        let panel = |panel: egui::Panel, side: &Side, most: f32| {
            panel.resizable(true).default_size(side.first).min_size(side.least).max_size(most)
        };
        let files = panel(egui::Panel::left(FILES.id), &FILES, sides.files_most())
            .frame(frame(crate::tree::MARGIN, 8.0))
            .show(ui, |ui| {
                // It is as wide as the user has it, whatever is in it.
                let room = ui.available_rect_before_wrap();
                let within = egui::UiBuilder::new().max_rect(room);
                crate::tree::show(&mut ui.new_child(within), self);
                ui.allocate_rect(room, egui::Sense::hover());
            });
        self.tree.drawn.panel = Some(files.response.rect);
        let files = files.response.rect.width();
        self.inspector = crate::inspector::Drawn::default();
        self.ai.last = crate::ai::pane::Drawn::default();
        // The chat is of the whole window, and at its edge, under the button that opens it. It and the
        // details draw the line at their left themselves: that of what is an AI's is another one, and
        // what is in them is not to move by it.
        let mut talk = 0.0;
        if chat {
            let shown = panel(egui::Panel::right(CHAT.id), &CHAT, sides.chat_most(files))
                .frame(frame(crate::ai::pane::MARGIN, 0.0))
                .show_separator_line(false)
                .show(ui, |ui| crate::ai::pane::show(ui, self));
            talk = shown.response.rect.width();
        }
        if sides.collapsed(collapsed) {
            // Of an id of its own: the panel is as wide as it was once it is open again.
            egui::Panel::right("info collapsed")
                .frame(frame(0.0, 8.0))
                .show_separator_line(false)
                .resizable(false)
                .exact_size(crate::inspector::COLLAPSED_W)
                .show(ui, |ui| crate::inspector::collapsed(ui, self));
        } else {
            panel(egui::Panel::right(INFO.id), &INFO, sides.info_most(files, talk))
                .frame(frame(crate::inspector::MARGIN, crate::inspector::FOOT))
                .show_separator_line(false)
                .show(ui, |ui| crate::inspector::show(ui, self));
        }
        egui::CentralPanel::default().frame(frame(crate::pane::MARGIN, 8.0)).show(ui, |ui| {
            match self.tab {
                Tab::Analysis => analysis::pane::show(ui, self),
                Tab::Kpi => kpi::pane::show(ui, self),
                Tab::TimeSeries | Tab::Geospatial => crate::pane::show(ui, self),
            }
        });

        // What is dragged goes into the tree, whatever the tab says that it is not over.
        if self.tree.carried.as_ref().is_some_and(|carried| carried.spot.is_some()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }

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
        // Options ▸ Controls: what the mouse does, another.
        self.chrome.controls = None;
        if let Some(mut draft) = self.controls_draft.take() {
            let mut geom = controls::Geom::default();
            match controls::window(ui.ctx(), &mut draft, &mut self.controls_showing, &mut geom) {
                None => self.controls_draft = Some(draft),
                Some(false) => {}
                Some(true) => {
                    self.set_settings(Settings { controls: draft, ..self.settings.clone() });
                }
            }
            self.chrome.controls = Some(geom);
        }
        // Options ▸ Plot Settings: how all of them are drawn.
        self.chrome.plot_settings = None;
        if let Some(mut draft) = self.plot_settings_draft.take() {
            let mut geom = plot_settings::Geom::default();
            match plot_settings::window(ui.ctx(), &mut draft, self.dark, &mut geom) {
                None => self.plot_settings_draft = Some(draft),
                Some(false) => {}
                Some(true) => self.set_settings(draft.over(&self.settings)),
            }
            self.chrome.plot_settings = Some(geom);
        }
        // Options ▸ Left Panel Settings: what is in it, and how it is at the start.
        self.chrome.left_panel_settings = None;
        if let Some(mut draft) = self.left_panel_draft.take() {
            let (mut geom, groups) = (left_panel_settings::Geom::default(), self.has_groups());
            match left_panel_settings::window(ui.ctx(), &mut draft, groups, &mut geom) {
                None => self.left_panel_draft = Some(draft),
                Some(false) => {}
                Some(true) => {
                    self.set_settings(Settings { left_panel: draft, ..self.settings.clone() });
                    // Also where the user had it another way since.
                    self.tree.view.arrange(draft.by);
                }
            }
            self.chrome.left_panel_settings = Some(geom);
        }
        // Options ▸ Table Settings: what KPIs are shown as.
        self.chrome.table_settings = None;
        if let Some(mut percent) = self.table_settings_draft.take() {
            let mut geom = kpi::settings::Geom::default();
            match kpi::settings::window(ui.ctx(), &mut percent, &mut geom) {
                None => self.table_settings_draft = Some(percent),
                Some(false) => {}
                Some(true) => self
                    .set_settings(Settings { relative_percent: percent, ..self.settings.clone() }),
            }
            self.chrome.table_settings = Some(geom);
        }
        // Options ▸ Language & Formatting.
        self.chrome.locale = None;
        if let Some(mut draft) = self.locale_draft.take() {
            let mut geom = locale_settings::Geom::default();
            match locale_settings::window(ui.ctx(), &mut draft, &mut geom) {
                None => self.locale_draft = Some(draft),
                Some(false) => {}
                Some(true) => self.set_settings(draft.over(&self.settings)),
            }
            self.chrome.locale = Some(geom);
        }
        // Options ▸ Advanced: what a time and a position are called.
        self.chrome.advanced = None;
        if let Some(mut draft) = self.advanced_draft.take() {
            let mut geom = advanced::Geom::default();
            match advanced::window(ui.ctx(), &mut draft, &mut geom) {
                None => self.advanced_draft = Some(draft),
                Some(None) => {}
                Some(Some(terms)) => {
                    self.set_settings(Settings { terms, ..self.settings.clone() });
                }
            }
            self.chrome.advanced = Some(geom);
        }
        // Options ▸ About: the version and the licences.
        self.chrome.about = None;
        if self.about {
            self.about = crate::about::window(ui.ctx(), &mut self.chrome.about);
        }
        // Options ▸ Post Processing Settings: which Python runs the scripts, and where they are.
        post::ui::dialog(ui.ctx(), self);
        post::derive::dialog(ui.ctx(), self);
        // Options ▸ Geospatial Settings: what can be under the paths.
        crate::geo::maps::dialog(ui.ctx(), self);
        // Set Alias, of a file or a series in the left panel.
        crate::tree::alias_dialog(ui.ctx(), self);
        // Export Plot, of one or of all.
        crate::export::ui::dialog(ui.ctx(), self);
        // Options ▸ Watermarking: what is over all of this.
        self.chrome.watermark = None;
        if let Some(mut draft) = self.watermark_draft.take() {
            let mut geom = watermark::Geom::default();
            let answer = watermark::window(ui.ctx(), &mut draft, &self.picture, &mut geom);
            if answer == Some(watermark::Answer::Apply) {
                self.set_settings(Settings { watermark: draft, ..self.settings.clone() });
            } else if answer != Some(watermark::Answer::Discard) {
                self.watermark_draft = Some(draft);
            }
            if answer == Some(watermark::Answer::Choose) {
                self.act(Action::PickWatermark);
            }
            self.chrome.watermark = Some(geom);
        }
        // Over all of them: the system's own, wherever it is.
        self.chrome.asks = crate::dialogs::window(ui, self);
        crate::chrome::window_edges(ui, self);
        crate::toasts::show(ui, self);
        // Wherever in the window files are dropped, they are opened: all of it says so.
        self.chrome.drop = crate::pane::file_drop(ui, ui.ctx().content_rect());
        let mark = self.watermark_draft.as_ref().unwrap_or(&self.settings.watermark);
        watermark::paint(ui.ctx(), mark, &mut self.picture, &mut self.letters, &self.jobs);

        self.apply_actions();
        if self.jobs.busy() > 0 {
            // Spinners turn while anything is being read.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(wait) = self.post.waits {
            ui.ctx().request_repaint_after(wait);
        }
    }
}

/// The names of a group and of those it is in, from the outermost in.
pub fn groups_to(ds: &Dataset, group: Option<GroupId>) -> Vec<&str> {
    let mut path: Vec<&str> = Vec::new();
    let mut next = group;
    while let Some(g) = next.and_then(|id| ds.group(id)) {
        path.push(&g.name);
        next = g.parent;
    }
    path.reverse();
    path
}

/// How many levels, from the innermost out, tell the most of some paths apart.
fn levels_apart(paths: &[Vec<&str>]) -> usize {
    let deepest = paths.iter().map(Vec::len).max().unwrap_or(0);
    let told = |levels: usize| {
        let ends = paths.iter().map(|p| &p[p.len().saturating_sub(levels)..]);
        ends.collect::<HashSet<_>>().len()
    };
    let best = told(deepest);
    (0..=deepest).find(|&levels| told(levels) == best).unwrap_or(deepest)
}

/// Whether two colours, each on a light ground and on a dark one, can hardly be told apart on
/// either.
fn alike(a: [Color32; 2], b: [Color32; 2]) -> bool {
    /// As far apart as two neighbouring families of the same grade are.
    const LEAST: f32 = 12.0;
    a.into_iter().zip(b).any(|(a, b)| carbon::apart(a, b) < LEAST)
}

/// What a series is drawn in: a place in the palette, whose colour is that of the theme and of the
/// palette picked in Options; for highlights a place among [`carbon::HIGHLIGHTS`], which are those
/// of the theme too; or a colour of the user's own, which stays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineColour {
    Place(usize),
    Mark(usize),
    Custom(Color32),
}

impl LineColour {
    /// As highlights are drawn in it, on a dark ground or on a light one.
    pub(crate) fn mark(self, dark: bool) -> carbon::Mark {
        match self {
            LineColour::Custom(c) => carbon::Mark::custom(c, dark),
            LineColour::Mark(i) => carbon::HIGHLIGHTS[usize::from(dark)][i % carbon::MARKS],
            LineColour::Place(_) => carbon::HIGHLIGHTS[usize::from(dark)][0],
        }
    }

    /// What a script calls it that has highlights in it: its name, or what it is made of.
    pub(crate) fn said(self) -> String {
        match self {
            LineColour::Mark(i) | LineColour::Place(i) => {
                carbon::HIGHLIGHT_NAMES[i % carbon::MARKS].to_owned()
            }
            LineColour::Custom(c) => format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b()),
        }
    }
}

/// The colours plotted series take, in turn: one of plotcore's palettes, or Carbon's, which is
/// the default and what a name nobody knows stands for.
pub fn palette(name: &str, dark: bool) -> Vec<Rgba> {
    let carbon = || {
        let part = |v: u8| f64::from(v) / 255.0;
        crate::carbon::CATEGORICAL[usize::from(dark)]
            .map(|c| Rgba::new(part(c.r()), part(c.g()), part(c.b()), 1.0))
            .to_vec()
    };
    plotcore::palette(name, dark).filter(|p| !p.is_empty()).unwrap_or_else(carbon)
}

/// The palettes there are, the default first.
pub fn palette_names() -> Vec<String> {
    let mut names = vec![crate::settings::DEFAULT_PALETTE.to_owned()];
    names.extend(plotcore::palette_names());
    names
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.jobs.dialogs().belong_to(frame);
        let mut frames = std::mem::take(&mut self.frames);
        let save = |app: &mut App| {
            if let Some(storage) = frame.storage_mut() {
                app.save(storage);
                storage.flush();
            }
        };
        if frames.draw(self, |app| app.draw(ui), save) == crate::crash::Frame::Failed {
            let log = crate::crash::log();
            self.notify(tr!("chrome-notice-crash", path = log.display()), true);
        }
        self.frames = frames;
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if std::mem::take(&mut self.pointer_taken) {
            crate::chrome::let_go(ctx, input);
        }
        #[cfg(target_os = "linux")]
        if let Some(drops) = &self.drops {
            let waits = self.jobs.dialogs().is_open();
            // As where winit says it: there is something over the window, whatever it is called.
            if drops.over() && !waits {
                input.hovered_files.push(egui::HoveredFile::default());
            }
            let dropped = drops.take();
            if !dropped.is_empty() && !waits {
                self.act(Action::Open(dropped));
            }
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let settings = match &mut self.kept {
            Some(kept) => &kept.write(&self.settings),
            None => &self.settings,
        };
        eframe::set_value(storage, crate::settings::KEY, settings);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // A script that never ends would go on without the viewer.
        self.stop_scripts();
        self.ai_exit();
        self.leave_maps();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_levels_as_tell_names_apart() {
        let paths =
            |p: &[&[&'static str]]| levels_apart(&p.iter().map(|p| p.to_vec()).collect::<Vec<_>>());
        assert_eq!(paths(&[&["run_1"], &["run_2"]]), 1);
        assert_eq!(paths(&[&["a", "run_1"], &["a", "run_2"]]), 1);
        assert_eq!(paths(&[&["run_1", "engine"], &["run_2", "engine"]]), 2);
        // One of them outside any group.
        assert_eq!(paths(&[&[], &["run_1"]]), 1);
        // The same place in two files: groups do not help, and are left out.
        assert_eq!(paths(&[&["run_1"], &["run_1"]]), 0);
        // Two files of two runs: what can be told apart is.
        assert_eq!(paths(&[&["run_1"], &["run_2"], &["run_1"], &["run_2"]]), 1);
    }
}
