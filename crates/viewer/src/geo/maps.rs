//! The maps that can be under the paths: those the user has, in a library that `basemap` keeps,
//! which of them is shown, and the dialog of Options ▸ Geospatial Settings that adds them, takes them
//! away, and says how the paths are drawn over them.
//!
//! What takes time is done by jobs, one at a time, and each ends with the list as it is then. A
//! map is closed before it is deleted: on Windows it could not be, otherwise.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use egui::{vec2, Context, CornerRadius, Id, Rect, RichText, Sense, Ui};
use serde::{Deserialize, Serialize};

use basemap::{Format, Layer, Library, Map, Progress};

use crate::app::{Action, App};
use crate::carbon::{self, Button, Hint, Severity, Size};
use crate::chrome;
use crate::files::{data_folder, name_of, Jobs, Msg};
use crate::names::Name;
use crate::text;
use crate::tr;

/// Where the maps are: with what a program has on this computer, as they are too large for what
/// Windows carries from one to another.
pub fn default_folder() -> PathBuf {
    data_folder(true).join("maps")
}

/// The colours of a map of vector tiles. One of pictures has its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Colours {
    /// Light if the viewer is, and dark if it is.
    #[default]
    Viewer,
    Light,
    Dark,
}

impl Colours {
    pub const ALL: [Colours; 3] = [Colours::Viewer, Colours::Light, Colours::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Colours::Viewer => tr!("map-colors-viewer"),
            Colours::Light => tr!("options-theme-light"),
            Colours::Dark => tr!("options-theme-dark"),
        }
    }

    pub(super) fn theme(self, dark: bool) -> egui::Theme {
        match self {
            Colours::Light => egui::Theme::Light,
            Colours::Viewer if !dark => egui::Theme::Light,
            Colours::Dark | Colours::Viewer => egui::Theme::Dark,
        }
    }
}

#[derive(Default)]
pub struct Maps {
    /// None until it is said where it is: nothing is kept, then.
    library: Option<Library>,
    pub list: Vec<Map>,
    /// How many bytes the library takes.
    size: u64,
    /// The map that is shown, open.
    pub(super) open: Option<(i64, Layer)>,
    pub doing: Option<Doing>,
    /// Held by a job from when it reads the list until that is sent, so that the last list to come
    /// is the newest.
    turn: Arc<Mutex<()>>,
    /// The dialog, while it is open.
    pub dialog: Option<Dialog>,
    /// Where it drew everything last frame, for the tests.
    pub last: Option<Geom>,
}

/// What is being done to the library.
pub enum Doing {
    /// A map is added, by the name of its file: copied, if it is said how far that is.
    Adding(String, Option<Arc<Progress>>),
    Removing,
}

/// What a job did.
pub struct Done {
    /// Whether it was what [`Maps::doing`] says.
    was: bool,
    /// The map it added.
    added: Option<i64>,
    failure: Option<String>,
    /// The maps there are, and how many bytes they take.
    list: Result<(Vec<Map>, u64), String>,
}

impl Maps {
    /// A map by its number.
    pub fn map(&self, id: Option<i64>) -> Option<&Map> {
        self.list.iter().find(|m| Some(m.id) == id)
    }

    /// Have the map that is shown open, and no other.
    pub(super) fn show(&mut self, ctx: &Context, id: Option<i64>) {
        let map = self.map(id).filter(|m| m.there);
        let is = self.open.as_ref().map(|(id, _)| *id);
        if is != map.map(|m| m.id) {
            self.open = map.map(|m| (m.id, Layer::open(m, ctx)));
        }
    }

    /// What is being done, for the card that says so.
    pub fn says(&self) -> Option<String> {
        Some(match self.doing.as_ref()? {
            Doing::Adding(name, Some(progress)) => {
                let [done, of] = progress.bytes();
                let part = if of > 0 { done as f64 / of as f64 * 100.0 } else { 0.0 };
                tr!("map-copying-part", name = name, part = format!("{:.0}", part))
            }
            Doing::Adding(name, None) => tr!("map-reading", name = name),
            Doing::Removing => tr!("map-deleting").to_owned(),
        })
    }

    /// Run `work` on the library, and have the list read anew.
    fn job(
        &self,
        jobs: &Jobs,
        was: bool,
        work: impl FnOnce(&Library) -> Result<Option<i64>, basemap::Error> + Send + 'static,
    ) {
        let Some(library) = self.library.clone() else { return };
        let turn = self.turn.clone();
        let run = move |send: &(dyn Fn(Msg) + Sync)| {
            // A panic is a bug, but must not leave the dialog waiting for ever.
            let all = std::panic::AssertUnwindSafe(|| {
                let (added, failure) = match work(&library) {
                    Ok(added) => (added, None),
                    Err(basemap::Error::Cancelled) => (None, None),
                    Err(e) => (None, Some(e.to_string())),
                };
                let turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
                let list = library.maps().map(|list| (list, library.size()));
                let list = list.map_err(|e| e.to_string());
                (Done { was, added, failure, list }, Some(turn))
            });
            let (done, _turn) = std::panic::catch_unwind(all).unwrap_or_else(|_| {
                let why = tr!("map-failed-bug").to_owned();
                (Done { was, added: None, failure: None, list: Err(why) }, None)
            });
            send(Msg::Maps(done));
        };
        if was {
            jobs.spawn(run);
        } else {
            jobs.spawn_quietly(run);
        }
    }
}

impl App {
    /// Keep maps in a folder from now on, and list those that are there.
    pub fn keep_maps_in(&mut self, folder: impl Into<PathBuf>) {
        self.maps.library = Some(Library::new(folder));
        self.maps.job(&self.jobs, false, |_| Ok(None));
    }

    /// Open the dialog, and look again which files are there: one that is used in place can be on a
    /// drive that has been plugged in since.
    pub(crate) fn open_maps(&mut self) {
        self.maps.dialog = Some(Dialog::default());
        self.maps.job(&self.jobs, false, |_| Ok(None));
    }

    /// The map that is to be under the paths.
    pub fn shown_map(&self) -> Option<&Map> {
        self.maps.map(self.settings.map)
    }

    /// Add a map from a file: a copy of it, or the file itself where it is.
    pub(crate) fn add_map(&mut self, path: &Path, copy: bool) {
        if self.maps.doing.is_some() || self.maps.library.is_none() {
            return;
        }
        let progress = copy.then(Arc::<Progress>::default);
        self.maps.doing = Some(Doing::Adding(name_of(path), progress.clone()));
        if let Some(dialog) = &mut self.maps.dialog {
            dialog.failure = None;
        }
        let path = path.to_owned();
        self.maps.job(&self.jobs, true, move |library| {
            let added = match &progress {
                Some(progress) => library.import(&path, progress),
                None => library.link(&path),
            };
            match added {
                Ok(map) => Ok(Some(map.id)),
                Err(basemap::Error::Cancelled) => Err(basemap::Error::Cancelled),
                Err(e) => Err(basemap::Error::NoMap(format!("{}: {e}", name_of(&path)))),
            }
        });
    }

    /// Delete one map, or with None all of them; those used in place are only forgotten.
    pub(crate) fn remove_maps(&mut self, id: Option<i64>) {
        if self.maps.doing.is_some() || self.maps.library.is_none() {
            return;
        }
        let goes = |other: i64| id.is_none_or(|id| id == other);
        if self.settings.map.is_some_and(goes) {
            self.settings.map = None;
        }
        // Its file is closed once this is done.
        if self.maps.open.as_ref().is_some_and(|(id, _)| goes(*id)) {
            self.maps.open = None;
        }
        self.maps.list.retain(|m| !goes(m.id));
        self.maps.doing = Some(Doing::Removing);
        if let Some(dialog) = &mut self.maps.dialog {
            dialog.failure = None;
        }
        self.maps.job(&self.jobs, true, move |library| {
            id.map_or_else(|| library.clear(), |id| library.remove(id)).map(|()| None)
        });
    }

    pub(crate) fn rename_map(&mut self, id: i64, name: String) {
        if let Some(map) = self.maps.list.iter_mut().find(|m| m.id == id) {
            if !name.trim().is_empty() {
                map.name = name.trim().to_owned();
            }
        }
        self.maps.job(&self.jobs, false, move |library| library.rename(id, &name).map(|()| None));
    }

    /// Stop copying a map.
    pub(crate) fn cancel_map(&self) {
        if let Some(Doing::Adding(_, Some(progress))) = &self.maps.doing {
            progress.cancel();
        }
    }

    pub(crate) fn maps_done(&mut self, done: Done) {
        if done.was {
            self.maps.doing = None;
        }
        let mut failure = done.failure;
        match done.list {
            // What is being deleted is there until it is gone.
            Ok(_) if matches!(self.maps.doing, Some(Doing::Removing)) => {}
            Ok((list, size)) => (self.maps.list, self.maps.size) = (list, size),
            Err(e) => {
                failure.get_or_insert(tr!("map-unread", e = e));
            }
        }
        if done.added.is_some() {
            self.settings.map = done.added;
        }
        if let Some(why) = failure {
            match &mut self.maps.dialog {
                Some(dialog) => dialog.failure = Some(why),
                None => self.notify(why, true),
            }
        }
    }

    /// The program ends: a copy that is not whole is taken away first, if that does not take
    /// long.
    pub(crate) fn leave_maps(&mut self) {
        self.maps.open = None;
        self.cancel_map();
        let start = std::time::Instant::now();
        while self.maps.doing.is_some() && start.elapsed().as_millis() < 1500 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.poll();
        }
    }
}

// --- the list over the map -----------------------------------------------------------------

/// What can be picked in the list over the map.
#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Map(Option<i64>),
    Dialog,
}

const PICK_W: f32 = 168.0;

const LIST_LINE: f32 = 24.0;

/// A list over the map that ends at `right`, and where it is. `entries` are in it while it is
/// open.
fn list(
    ui: &mut Ui,
    (label, says): (&'static str, &str),
    (right, middle): (f32, f32),
    hint: &str,
    entries: impl FnOnce(&mut Ui),
) -> Rect {
    let width = carbon::Dropdown::inline_width(ui, says, 8.0, carbon::LABEL).min(PICK_W);
    let at = egui::pos2(right - width, (middle - LIST_LINE / 2.0).round());
    let rect = Rect::from_min_size(at, vec2(width, LIST_LINE));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(label));
    carbon::Dropdown::new(label, says)
        .inline()
        .width(width)
        .height(LIST_LINE)
        .font(carbon::LABEL)
        .show(&mut child, entries)
        .hint(hint);
    rect
}

/// Where the list over the map is, and its entries while it is open.
#[derive(Clone, Debug, Default)]
pub struct Lists {
    pub map: Option<Rect>,
    pub maps: Vec<(Option<i64>, Rect)>,
}

/// The list at the right end of `bar`: which map is under the paths.
pub(super) fn switcher(ui: &mut Ui, app: &mut App, bar: Rect) -> Lists {
    let mut lists = Lists::default();
    let name = app.shown_map().map_or(tr!("map-none"), |m| m.name.as_str());
    let is = Pick::Map(app.shown_map().map(|m| m.id));
    let mut picked = is;
    let right = bar.right() - crate::pane::MARGIN;
    let hint = tr!("map-pick.hint");
    let at = (right, bar.center().y);
    let rect = list(ui, ("map under the paths", name), at, hint, |ui| {
        let none = carbon::option(ui, &mut picked, Pick::Map(None), tr!("map-none"));
        lists.maps.push((None, none.rect));
        for map in &app.maps.list {
            let pick = Pick::Map(Some(map.id));
            let entry = carbon::option(ui, &mut picked, pick, map.name.as_str());
            lists.maps.push((Some(map.id), entry.rect));
        }
        carbon::option(ui, &mut picked, Pick::Dialog, tr!("map-dialog"));
    });
    lists.map = Some(rect);
    match picked {
        Pick::Dialog => app.act(Action::MapsDialog),
        Pick::Map(id) if picked != is => app.act(Action::ShowMap(id)),
        Pick::Map(_) => {}
    }
    lists
}

// --- the dialog ----------------------------------------------------------------------------

/// What is seen of the dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    /// The maps that can be under the paths.
    #[default]
    Maps,
    /// How the paths are drawn over them.
    Settings,
}

/// The dialog of Options ▸ Geospatial Settings while it is open.
#[derive(Default)]
pub struct Dialog {
    pub page: Page,
    /// The map that is given another name, what is written of that, and whether the field for it
    /// is there only now.
    naming: Option<(i64, String, bool)>,
    /// What is to be deleted, once that is confirmed: a map, or with None all.
    sure: Option<Option<i64>>,
    /// Why the last thing that was asked for could not be done.
    pub failure: Option<String>,
}

/// Where the dialog drew its widgets.
#[derive(Clone, Debug, Default)]
pub struct Geom {
    pub rect: Option<Rect>,
    /// What shows the maps, and what the settings.
    pub pages: Vec<Rect>,
    /// Whether roads that are driven more than once are drawn as one.
    pub merge: Option<Rect>,
    /// Whether what the plots show of a path is drawn over all the rest of it.
    pub on_top: Option<Rect>,
    pub none: Option<Rect>,
    pub rows: Vec<RowGeom>,
    /// What picks the colours of vector maps.
    pub colours: Vec<(Colours, Rect)>,
    pub add: Option<Rect>,
    pub link: Option<Rect>,
    pub cancel: Option<Rect>,
    pub clear: Option<Rect>,
    /// What asks whether to delete, and what does.
    pub keep: Option<Rect>,
    pub delete: Option<Rect>,
    pub close: Option<Rect>,
}

#[derive(Clone, Copy, Debug)]
pub struct RowGeom {
    pub id: i64,
    /// What has it shown, or the field its name is written in.
    pub name: Rect,
    pub rename: Rect,
    pub remove: Rect,
}

const MODAL_W: f32 = 640.0;
/// The × at the right of a map.
const REMOVE_W: f32 = 24.0;
/// How much of the window's height the dialog needs beside its list, and what that has of it.
const REST_H: f32 = 544.0;
const LIST_H: std::ops::RangeInclusive<f32> = 80.0..=320.0;

/// Options ▸ Geospatial Settings, if it is open: a dialog over everything else. What is done in it
/// is done.
pub fn dialog(ctx: &Context, app: &mut App) {
    app.maps.last = None;
    let Some(mut dialog) = app.maps.dialog.take() else { return };
    let mut geom = Geom::default();
    let mut open = true;
    // Escape leaves the field first.
    let naming = dialog.naming.is_some();
    let modal = carbon::modal(ctx, "maps", MODAL_W, |ui| {
        carbon::modal_body(ui, tr!("chrome-geo-settings"), |ui| {
            let pages =
                [(Page::Maps, tr!("map-page-maps")), (Page::Settings, tr!("map-page-settings"))];
            geom.pages = carbon::tabs(ui, &mut dialog.page, &pages);
            ui.add_space(4.0);
            match dialog.page {
                Page::Maps => contents(ui, app, &mut dialog, &mut geom),
                Page::Settings => settings(ui, app, &mut geom),
            }
        });
        let [close] =
            carbon::button_row(ui, MODAL_W, [(Button::primary(tr!("common-close")), true)]);
        geom.close = Some(close.rect);
        open = !close.clicked();
    });
    geom.rect = Some(modal.response.rect);
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if carbon::left(&modal) && !(naming && escape) {
        // It asks, and that is a no; or it is closed.
        open = escape && dialog.sure.take().is_some();
    }
    app.maps.last = Some(geom);
    if open {
        app.maps.dialog = Some(dialog);
    }
}

fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(carbon::LABEL)
}

/// How the paths are drawn.
fn settings(ui: &mut Ui, app: &mut App, geom: &mut Geom) {
    let mut merge = app.settings.merge_roads;
    let tick = carbon::checkbox(ui, &mut merge, tr!("map-merge"));
    geom.merge = Some(tick.rect);
    if tick.changed() {
        app.act(Action::MergeRoads(merge));
    }
    carbon::helper(ui, tr!("map-merge-about"));
    ui.add_space(12.0);
    let mut on_top = app.settings.selected_on_top;
    let tick = carbon::checkbox(ui, &mut on_top, tr!("map-on-top"));
    geom.on_top = Some(tick.rect);
    if tick.changed() {
        app.act(Action::SelectedOnTop(on_top));
    }
    carbon::helper(ui, tr!("map-on-top-about"));
}

fn contents(ui: &mut Ui, app: &mut App, dialog: &mut Dialog, geom: &mut Geom) {
    let t = carbon::of(ui);
    let about = tr!("map-about");
    carbon::helper(ui, about);
    ui.add_space(4.0);

    let idle = app.maps.doing.is_none();
    let shown = app.shown_map().map(|m| m.id);
    let mut picked = shown;
    geom.none = Some(carbon::radio_value(ui, &mut picked, None, tr!("map-none")).rect);
    let most = ui.ctx().content_rect().height() - REST_H;
    egui::ScrollArea::vertical()
        .id_salt("maps")
        .max_height(most.clamp(*LIST_H.start(), *LIST_H.end()))
        .show(ui, |ui| {
            let width = ui.available_width();
            for i in 0..app.maps.list.len() {
                let map = app.maps.list[i].clone();
                ui.push_id(map.id, |ui| {
                    ui.set_width(width);
                    geom.rows.push(row(ui, app, dialog, &map, &mut picked, idle));
                });
            }
        });
    if picked != shown {
        app.act(Action::ShowMap(picked));
    }

    ui.add_space(4.0);
    let is = app.settings.map_colours;
    let mut colours = is;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.label(carbon::key(ui, tr!("map-vector-colors")));
        for of in Colours::ALL {
            let pick = carbon::radio_value(ui, &mut colours, of, of.label());
            geom.colours.push((of, pick.rect));
            pick.hint(tr!("map-vector-colors.hint"));
        }
    });
    if colours != is {
        app.act(Action::ColourMap(colours));
    }
    ui.add_space(4.0);
    ui.add_enabled_ui(idle, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            let add = ui.add(Button::primary(tr!("map-add-copy")).width(160.0));
            let link = ui.add(Button::secondary(tr!("map-add-link")).width(160.0));
            (geom.add, geom.link) = (Some(add.rect), Some(link.rect));
            if add.clicked() {
                app.act(Action::PickMap(true));
            }
            if link.clicked() {
                app.act(Action::PickMap(false));
            }
            add.hint(tr!("map-add-copy.hint"));
            link.hint(tr!("map-add-link.hint"));
        });
    });
    match &app.maps.doing {
        Some(Doing::Adding(name, Some(progress))) => {
            let [done, of] = progress.bytes();
            let says = match of {
                0 => tr!("map-looking", name = name),
                _ => {
                    tr!("map-copying", name = name, done = text::bytes(done), of = text::bytes(of))
                }
            };
            let part = if of > 0 { (done as f64 / of as f64) as f32 } else { 0.0 };
            ui.label(carbon::numbers_in(&says, carbon::LABEL, t.text_secondary));
            ui.horizontal(|ui| {
                let cancel = Button::ghost(tr!("common-cancel")).size(Size::Xs);
                let wide = cancel.least_width(ui).max(72.0);
                let size = vec2((ui.available_width() - wide - 8.0).max(0.0), 24.0);
                let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
                let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
                ui.painter().rect_filled(track, CornerRadius::ZERO, t.border_subtle_01);
                let full = track.with_max_x(track.left() + track.width() * part);
                ui.painter().rect_filled(full, CornerRadius::ZERO, t.interactive);
                let percent = f64::from(part) * 100.0;
                response.widget_info(|| {
                    let mut info = egui::WidgetInfo::new(egui::Role::ProgressIndicator);
                    info.value = Some(percent);
                    info
                });
                let cancel = ui.add(cancel.width(wide));
                geom.cancel = Some(cancel.rect);
                if cancel.clicked() {
                    app.cancel_map();
                }
            });
        }
        Some(_) => {
            let says = app.maps.says().unwrap_or_default();
            ui.horizontal(|ui| {
                ui.add(carbon::spinner(ui, 16.0));
                ui.label(small(says).color(t.text_secondary));
            });
        }
        None => {}
    }
    if let Some(why) = &dialog.failure {
        carbon::notification(ui, Severity::Error, |ui| {
            ui.add(egui::Label::new(why.as_str()).wrap());
        });
    }
    if let Some(of) = dialog.sure {
        sure(ui, app, dialog, geom, of);
    }

    ui.add_space(4.0);
    let folder = app.maps.library.as_ref().map(|l| l.folder().to_owned()).unwrap_or_default();
    let says = tr!("map-size-in", size = text::bytes(app.maps.size), folder = folder.display());
    let font = carbon::sans(carbon::LABEL);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        let [show, clear] = [tr!("map-open-folder"), tr!("map-clear")]
            .map(|text| Button::ghost(text).size(Size::Xs))
            .map(|button| (button.least_width(ui).max(96.0), button))
            .map(|(wide, button)| (wide, button.width(wide)));
        let room = (ui.available_width() - show.0 - clear.0 - 2.0).max(0.0);
        let (rect, response) = ui.allocate_exact_size(vec2(room, 24.0), Sense::hover());
        let fitted = Name::plain(says.as_str()).fitted(ui.ctx(), &font, room - 8.0);
        let galley = ui.fonts_mut(|f| f.layout_job(fitted.job(&font, t.text_helper)));
        let at = egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, t.text_helper);
        response.hint(says);
        if ui.add(show.1).clicked() {
            if let Err(e) = crate::post::open_folder(&folder) {
                dialog.failure = Some(e);
            }
        }
        let any = idle && (!app.maps.list.is_empty() || app.maps.size > 0);
        let clear = ui.add_enabled(any, clear.1);
        geom.clear = Some(clear.rect);
        if clear.clicked() {
            dialog.sure = Some(None);
        }
        clear.hint(tr!("map-clear.hint"));
    });
}

/// One map: what has it shown, what it is, and what renames it and takes it away.
fn row(
    ui: &mut Ui,
    app: &mut App,
    dialog: &mut Dialog,
    map: &Map,
    picked: &mut Option<i64>,
    idle: bool,
) -> RowGeom {
    let t = carbon::of(ui);
    let font = carbon::sans(carbon::BODY);
    let mut geom =
        RowGeom { id: map.id, name: Rect::NOTHING, rename: Rect::NOTHING, remove: Rect::NOTHING };
    let rename = Button::ghost(tr!("analysis-tab-rename")).size(Size::Xs);
    let rename_w = rename.least_width(ui).max(72.0);
    let width = (ui.available_width() - rename_w - REMOVE_W - 16.0).max(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let size = vec2(width, 24.0);
        let written = match &mut dialog.naming {
            Some((id, name, fresh)) if *id == map.id => Some((name, fresh)),
            _ => None,
        };
        match written {
            Some((name, fresh)) => {
                let field = carbon::text_field(ui, name, "map name", "", size);
                if std::mem::take(fresh) {
                    field.request_focus();
                }
                geom.name = field.rect;
                if field.lost_focus() {
                    let name = name.clone();
                    dialog.naming = None;
                    if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && name != map.name {
                        app.act(Action::RenameMap(map.id, name));
                    }
                }
            }
            None => {
                ui.allocate_ui(size, |ui| {
                    ui.set_min_size(size);
                    let name = Name::plain(map.name.as_str());
                    let name = name.fitted(ui.ctx(), &font, width - 32.0);
                    let pick = carbon::radio_value(ui, picked, Some(map.id), name.text());
                    geom.name = pick.rect;
                    pick.hint(tr!("map-use.hint"));
                });
            }
        }
        let rename = ui.add(rename.width(rename_w));
        geom.rename = rename.rect;
        if rename.clicked() {
            dialog.naming = Some((map.id, map.name.clone(), true));
        }
        let (rect, _) = ui.allocate_exact_size(vec2(REMOVE_W, 24.0), Sense::hover());
        geom.remove = rect;
        let hint = match map.copied {
            true => tr!("map-delete-copy"),
            false => tr!("map-forget"),
        };
        let id = Id::unique(("remove map", map.id));
        if chrome::close_button(ui, rect, id, hint).clicked() && idle {
            match map.copied {
                true => dialog.sure = Some(Some(map.id)),
                false => app.act(Action::RemoveMap(map.id)),
            }
        }
    });
    let line = |ui: &mut Ui, text: String, colour| {
        ui.horizontal(|ui| {
            ui.add_space(26.0);
            let text = carbon::numbers_in(&text, carbon::LABEL, colour);
            ui.add(egui::Label::new(text).truncate());
        });
    };
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.spacing_mut().interact_size.y = 16.0;
    line(ui, says(map), t.text_secondary);
    let credit = [map.about.credit.as_str(), map.about.license.as_str()];
    let credit: Vec<&str> = credit.into_iter().filter(|s| !s.is_empty()).collect();
    if !credit.is_empty() {
        line(ui, credit.join(" · "), t.text_helper);
    }
    if !map.there {
        line(ui, tr!("map-not-there", path = map.path.display()), t.text_error);
    } else if !map.copied {
        line(ui, tr!("map-in-place", path = map.path.display()), t.text_helper);
    }
    ui.add_space(8.0);
    geom
}

/// What a map is, in a line.
fn says(map: &Map) -> String {
    let about = &map.about;
    let [least, most] = about.zooms;
    let mut parts = vec![
        match about.format {
            Format::Vector => tr!("map-vector").to_owned(),
            pictures => tr!("map-pictures", format = pictures.label()),
        },
        if least == most {
            tr!("map-zoom", most = most)
        } else {
            tr!("map-zooms", least = least, most = most)
        },
        text::bytes(map.size),
    ];
    if let Some([west, east, south, north]) = about.bounds {
        // As exact as it takes to tell one end from the other.
        let metres = basemap::distance([west, south], [east, north]) / 10.0;
        let at = |place| super::place_said(place, metres);
        parts.push(tr!("map-from-to", from = at([west, south]), to = at([east, north])));
    }
    parts.join(" · ")
}

/// Ask whether a map, or all of them, are to be deleted.
fn sure(ui: &mut Ui, app: &mut App, dialog: &mut Dialog, geom: &mut Geom, of: Option<i64>) {
    let says = match of {
        Some(id) => match app.maps.map(Some(id)) {
            Some(map) => tr!("map-delete-one", name = map.name, size = text::bytes(map.size)),
            None => {
                dialog.sure = None;
                return;
            }
        },
        None => {
            let copies = app.maps.list.iter().filter(|m| m.copied).count();
            let size = text::bytes(app.maps.size);
            match copies {
                0 => tr!("map-delete-rest", size = size),
                n => tr!("map-delete-all", n = n, size = size),
            }
        }
    };
    carbon::notification(ui, Severity::Warning, |ui| {
        ui.add(egui::Label::new(says).wrap());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            let keep = ui.add(Button::secondary(tr!("common-cancel")).size(Size::Xs).width(96.0));
            let delete = ui.add(Button::danger(tr!("map-delete")).size(Size::Xs).width(96.0));
            (geom.keep, geom.delete) = (Some(keep.rect), Some(delete.rect));
            if keep.clicked() {
                dialog.sure = None;
            }
            if delete.clicked() {
                dialog.sure = None;
                app.act(match of {
                    Some(id) => Action::RemoveMap(id),
                    None => Action::ClearMaps,
                });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use basemap::About;

    #[test]
    fn a_map_is_told_by_what_it_is() {
        let about = About {
            format: Format::Jpeg,
            side: 256,
            zooms: [0, 14],
            bounds: Some([8.48, 8.99, 53.01, 53.61]),
            credit: String::new(),
            license: String::new(),
        };
        let mut map = Map {
            id: 1,
            name: "Bremen".into(),
            path: "/maps/1.mbtiles".into(),
            copied: true,
            size: 29 << 20,
            there: true,
            about,
        };
        assert_eq!(
            says(&map),
            "JPEG pictures · zoom 0 to 14 · 29.0 MiB · 53.01° N, 8.48° E to 53.61° N, 8.99° E"
        );
        (map.about.bounds, map.about.zooms) = (None, [3, 3]);
        assert_eq!(says(&map), "JPEG pictures · zoom 3 · 29.0 MiB");
        map.about.format = Format::Vector;
        assert_eq!(says(&map), "Vector tiles · zoom 3 · 29.0 MiB");
    }
}
