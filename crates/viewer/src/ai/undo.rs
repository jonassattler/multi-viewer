//! What the AI changed of what is seen, to be taken back: everything as it was before, whichever of
//! its tools changed it.

use std::collections::{HashMap, HashSet};

use tsmodel::Unit;

use crate::analysis::layout::Pages;
use crate::app::{App, LineColour, Selection, Transform};
use crate::colourmap::ColourMap;
use crate::figure::Pin;
use crate::files::{FileId, SeriesKey};
use crate::geo::Remembered;
use crate::kpi::table::View;
use crate::layout::{ItemId, Pane};
use crate::names::Aliases;
use crate::post::Derived;
use crate::style::Styled;
use crate::tab::Tab;
use crate::units::UnitConvert;

/// All that is seen and was set, at one moment. What scripts made is shared with it and not copied.
pub struct Scene {
    tab: Tab,
    selection: Selection,
    plots: Pane,
    window: (Option<[f64; 2]>, bool),
    pins: Vec<Pin>,
    analysis: Pages,
    kpis: Pages,
    views: HashMap<ItemId, View>,
    geo: Remembered,
    aliases: Aliases,
    transforms: HashMap<SeriesKey, Transform>,
    units: HashMap<SeriesKey, Unit>,
    converts: HashMap<SeriesKey, UnitConvert>,
    styles: HashMap<SeriesKey, Styled>,
    colours: HashMap<SeriesKey, LineColour>,
    colour_maps: HashMap<SeriesKey, ColourMap>,
    results: Vec<Derived>,
}

impl Scene {
    pub fn of(app: &App) -> Scene {
        Scene {
            tab: app.tab,
            selection: app.selection,
            plots: app.pane.model.clone(),
            window: (app.pane.x_view, app.pane.x_follow),
            pins: app.pane.pins.clone(),
            analysis: app.analysis.pages.clone(),
            kpis: app.kpi.pages.clone(),
            views: app.kpi.views.clone(),
            geo: app.geo.remember(),
            aliases: app.aliases.clone(),
            transforms: app.transforms.clone(),
            units: app.unit_overrides.clone(),
            converts: app.unit_picks.clone(),
            styles: app.styles.clone(),
            colours: app.colours.clone(),
            colour_maps: app.colour_maps.clone(),
            results: app.post.results.clone(),
        }
    }

    /// Whether nothing was changed from one to the other that would be missed. Where somebody only
    /// looks -- which tab, what of the time, what is selected -- is not: that is changed all the time.
    pub fn same(&self, other: &Scene) -> bool {
        let results = || self.results.iter().zip(&other.results).all(|(a, b)| a.same(b));
        self.plots.items == other.plots.items
            && self.pins == other.pins
            && self.analysis.all == other.analysis.all
            && self.kpis.all == other.kpis.all
            && self.views == other.views
            && self.geo.same(&other.geo)
            && self.aliases.same(&other.aliases)
            && self.transforms == other.transforms
            && self.units == other.units
            && self.converts == other.converts
            && self.styles == other.styles
            && self.colour_maps == other.colour_maps
            && self.results.len() == other.results.len()
            && results()
    }

    /// The same with where somebody looks.
    pub fn looks_same(&self, other: &Scene) -> bool {
        self.tab == other.tab
            && self.selection == other.selection
            && self.window == other.window
            && self.same(other)
    }

    /// Have everything as it was then. Files that were closed since stay closed, and those that
    /// were opened stay open.
    pub fn restore(&self, app: &mut App) {
        app.restore_results(&self.results);
        app.pane.model.clone_from(&self.plots);
        app.analysis.pages.clone_from(&self.analysis);
        app.kpi.pages.clone_from(&self.kpis);
        app.kpi.views.clone_from(&self.views);
        app.geo.restore(&self.geo);
        app.aliases.restore(&self.aliases);
        app.styles.clone_from(&self.styles);
        app.colours.clone_from(&self.colours);
        app.colour_maps.clone_from(&self.colour_maps);
        app.unit_picks.clone_from(&self.converts);
        // What scripts made of a series with another unit, or of one that was elsewhere, is made
        // again.
        let units = std::mem::replace(&mut app.unit_overrides, self.units.clone());
        let transforms = std::mem::replace(&mut app.transforms, self.transforms.clone());
        let other = |key: SeriesKey| units.get(&key) != self.units.get(&key);
        app.spoil_results(other);
        let keys: HashSet<SeriesKey> =
            transforms.keys().chain(self.transforms.keys()).copied().collect();
        let moved = keys.into_iter().filter(|key| transforms.get(key) != self.transforms.get(key));
        let moved: HashSet<FileId> = moved.map(|key| key.file).collect();
        moved.into_iter().for_each(|file| app.series_moved(file));
        (app.pane.x_view, app.pane.x_follow) = self.window;
        app.pane.pins.clone_from(&self.pins);
        (app.tab, app.selection) = (self.tab, self.selection);
        // Of what is no longer open nothing is left, nor of what was read anew as something else.
        let mut gone: HashSet<FileId> =
            self.files().into_iter().filter(|&id| app.dataset(id).is_none()).collect();
        gone.extend(self.plotted().filter(|&key| app.info(key).is_none()).map(|key| key.file));
        if !gone.is_empty() {
            app.forget(&gone);
            if matches!(app.selection, Selection::File(file) if gone.contains(&file)) {
                app.selection = Selection::None;
            }
        }
        app.generation += 1;
    }

    fn plotted(&self) -> impl Iterator<Item = SeriesKey> + '_ {
        self.plots.plotted().chain(self.analysis.plotted()).chain(self.kpis.plotted())
    }

    /// The files, and what scripts made, that anything in it is of.
    fn files(&self) -> HashSet<FileId> {
        let mut all: HashSet<FileId> = self.results.iter().map(|d| d.id).collect();
        let set = self.transforms.keys().chain(self.units.keys()).chain(self.converts.keys());
        let drawn = self.styles.keys().chain(self.colours.keys()).chain(self.colour_maps.keys());
        all.extend(self.plotted().map(|key| key.file));
        all.extend(set.chain(drawn).map(|key| key.file));
        all.extend(self.geo.files());
        all.extend(match self.selection {
            Selection::File(file) | Selection::Group(file, _) => Some(file),
            Selection::Series(key) => Some(key.file),
            Selection::None => None,
        });
        all
    }
}

// --- by what was said --------------------------------------------------------------------------

/// What the AI changed after something the user said.
pub struct Turn {
    /// Which of the chat's entries that is.
    pub at: usize,
    pub before: Scene,
    pub after: Scene,
    /// Whether the two differ in anything that is seen.
    differ: bool,
    pub undone: bool,
}

/// Those of a chat, in their order. Taking one back takes back those after it as well.
#[derive(Default)]
pub struct Turns {
    all: Vec<Turn>,
}

/// So many can be taken back.
const MOST: usize = 30;

/// What can be done with a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Can {
    Undo,
    Redo,
    /// It was taken back together with one before it.
    Nothing,
}

impl Turns {
    /// The AI is about to change something, for what the user said in entry `at`.
    pub fn begin(&mut self, at: usize, app: &App) {
        if self.all.last().is_some_and(|turn| turn.at == at) {
            return;
        }
        // What was taken back is over once it goes on in another way.
        self.all.retain(|turn| !turn.undone);
        if self.all.len() == MOST {
            self.all.remove(0);
        }
        let (before, after) = (Scene::of(app), Scene::of(app));
        self.all.push(Turn { at, before, after, differ: false, undone: false });
    }

    /// It did.
    pub fn end(&mut self, at: usize, app: &App) {
        if let Some(turn) = self.all.last_mut().filter(|turn| turn.at == at) {
            turn.after = Scene::of(app);
            turn.differ = !turn.before.looks_same(&turn.after);
        }
    }

    /// What can be done with what was changed for entry `at`, if anything was.
    pub fn can(&self, at: usize) -> Option<Can> {
        let i = self.all.iter().position(|turn| turn.at == at)?;
        let turn = &self.all[i];
        if !turn.differ {
            return None;
        }
        Some(match turn.undone {
            false => Can::Undo,
            true if i == 0 || !self.all[i - 1].undone => Can::Redo,
            true => Can::Nothing,
        })
    }

    /// A script has another key now, also in what was before.
    pub fn renamed(&mut self, from: &str, to: &str) {
        for turn in &mut self.all {
            for d in turn.before.results.iter_mut().chain(&mut turn.after.results) {
                d.renamed(from, to);
            }
        }
    }

    /// Whether something was changed since that would be lost with it.
    pub fn changed_since(&self, at: usize, app: &App) -> bool {
        let Some(turn) = self.all.iter().find(|turn| turn.at == at) else { return false };
        let left = if turn.undone { &turn.before } else { &turn.after };
        !left.same(&Scene::of(app))
    }

    /// Take back what was changed for entry `at`, or have it again. Whether it is undone then.
    pub fn turn(&mut self, at: usize, app: &mut App) -> Option<bool> {
        let can = self.can(at)?;
        let i = self.all.iter().position(|turn| turn.at == at)?;
        match can {
            Can::Nothing => return None,
            Can::Undo => {
                self.all[i].before.restore(app);
                self.all[i..].iter_mut().for_each(|turn| turn.undone = true);
            }
            Can::Redo => {
                self.all[i].after.restore(app);
                self.all[i].undone = false;
            }
        }
        Some(self.all[i].undone)
    }
}
