//! The menu of a path, below its slider beside the map: its colour, and the time series that are
//! drawn beside it.
//!
//! ```text
//! ● Path Color        ▸
//! Add Time Series     ▸   In the plots: ● speed …   Others: …
//! ---------------------
//! On the map
//! ◐ speed [km/h]      ▸   its colour map, and what takes it off again
//! ```

use std::sync::Arc;

use egui::{Color32, Id, Rect, Response, Ui};

use super::{dialog, PathKey};
use crate::app::{Action, App, LineColour};
use crate::carbon::{self, Hint};
use crate::colourmap::{self, Swatch};
use crate::files::SeriesKey;
use crate::search::Pattern;

/// How wide the list of the series to add is, and how tall it gets and one of them is.
const LIST_W: f32 = 300.0;
const LIST_H: f32 = 264.0;
const ROW_H: f32 = 24.0;

/// What is typed to find a series to add, and what there is of that.
#[derive(Default)]
pub struct Find {
    query: String,
    list: Option<(ListOf, Arc<Vec<Row>>)>,
    /// The frame the list was last open in: it is typed in at once when it is opened.
    open: u64,
}

/// A line of the list: what those below it are, or one of them.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Heading(&'static str),
    Series(SeriesKey),
}

/// What the list goes by.
#[derive(Clone, PartialEq)]
struct ListOf {
    generation: u64,
    query: String,
    path: PathKey,
    plotted: usize,
    on_map: Vec<SeriesKey>,
}

/// The menu `button` opens for a path in `colour`. Where its items are goes into `seen`.
pub fn show(
    button: &Response,
    app: &App,
    path: &PathKey,
    colour: Color32,
    find: &mut Find,
    seen: &mut Vec<(String, Rect)>,
) -> Vec<Action> {
    let mut acts = Vec::new();
    carbon::menu(button).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let swatch = Some(Swatch::One(colour));
        let item = carbon::submenu(ui, "Path Color", swatch, |ui| {
            colours(ui, app, path, colour, &mut acts, seen);
        });
        seen.push(("Path Color".to_owned(), item.rect));
        let item = carbon::submenu(ui, "Add Time Series", None, |ui| {
            add(ui, app, path, find, &mut acts, seen);
        });
        seen.push(("Add Time Series".to_owned(), item.rect));
        let on_map = app.geo.on_map().iter().copied();
        let those: Vec<SeriesKey> =
            on_map.filter(|&key| app.path_of(key).as_ref() == Some(path)).collect();
        if those.is_empty() {
            return;
        }
        carbon::menu_divider(ui);
        carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, "On the map")));
        for key in those {
            let name = app.label(key);
            let font = egui::TextStyle::Button.resolve(ui.style());
            let text = name.job(&font, Color32::PLACEHOLDER);
            let item = carbon::submenu(ui, text, app.map_swatch(key), |ui| {
                of_series(ui, app, key, &mut acts, seen);
            });
            seen.push((name.text().to_owned(), item.rect));
        }
    });
    acts
}

/// What can be set of a series on the map: its colour map, and that it is no longer there.
pub fn of_series(
    ui: &mut Ui,
    app: &App,
    key: SeriesKey,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    colourmap::menu(ui, app, key, false, acts, seen);
    carbon::menu_divider(ui);
    let off = carbon::menu_item(ui, "Remove from Map");
    seen.push(("Remove from Map".to_owned(), off.rect));
    let hint = match app.pane.model.contains(key) {
        true => "Its plot stays, and stays in these colors until its Plot Settings say otherwise",
        false => "It is not plotted: it is nowhere then",
    };
    if off.hint(hint).clicked() {
        acts.push(Action::TakeOffMap(key));
        ui.close();
    }
}

/// The colours a path can have.
fn colours(
    ui: &mut Ui,
    app: &App,
    path: &PathKey,
    colour: Color32,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let place = app.geo.place_of_colour(path);
    let custom = place.is_none().then_some(Swatch::One(colour));
    let own = carbon::submenu(ui, "Custom", custom, |ui| {
        carbon::in_menu(ui, |ui| {
            let mut colour = colour;
            let opaque = egui::color_picker::Alpha::Opaque;
            // As wide as the numbers over it.
            ui.spacing_mut().slider_width = 200.0;
            if egui::color_picker::color_picker_color32(ui, &mut colour, opaque) {
                acts.push(Action::SetPathColour(path.clone(), LineColour::Custom(colour)));
            }
            seen.push(("Custom color".to_owned(), ui.min_rect()));
        });
    });
    seen.push(("Custom".to_owned(), own.rect));
    carbon::menu_divider(ui);
    let dark = usize::from(app.dark);
    for (i, (name, c)) in carbon::PATH_NAMES[dark].into_iter().zip(carbon::PATHS[dark]).enumerate()
    {
        let item = carbon::menu_colour(ui, name, c, place == Some(i));
        seen.push((name.to_owned(), item.rect));
        if item.hint("Another path that has it gets the color this one has").clicked() {
            acts.push(Action::SetPathColour(path.clone(), LineColour::Place(i)));
        }
    }
}

/// The series that were recorded on the path and are not on the map yet, those that are plotted
/// first, each with the colour it has there: a click puts one on it, and the list stays open for
/// more.
fn add(
    ui: &mut Ui,
    app: &App,
    path: &PathKey,
    find: &mut Find,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    ui.set_width(LIST_W);
    ui.spacing_mut().item_spacing.y = 0.0;
    let search = carbon::search(ui, &mut find.query, "series query", "Search time series", 32.0);
    seen.push(("Search time series".to_owned(), search.rect));
    let now = ui.ctx().cumulative_frame_nr();
    if std::mem::replace(&mut find.open, now) + 1 < now {
        search.request_focus();
    }
    let of = ListOf {
        generation: app.generation,
        query: find.query.clone(),
        path: path.clone(),
        plotted: app.pane.model.count(),
        on_map: app.geo.on_map().to_vec(),
    };
    if find.list.as_ref().is_none_or(|(was, _)| *was != of) {
        let list = rows(app, path, &of.query);
        find.list = Some((of, Arc::new(list)));
    }
    let Some((_, list)) = find.list.clone() else { return };
    if list.is_empty() {
        let says = match find.query.is_empty() {
            true => "Every time series of this path is on the map",
            false => "No time series is called that",
        };
        carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, says)));
    }
    ui.spacing_mut().button_padding.x = carbon::MENU_INSET;
    ui.spacing_mut().interact_size.y = ROW_H;
    egui::ScrollArea::vertical().max_height(LIST_H).id_salt("series to add").show(ui, |ui| {
        ui.set_min_width(LIST_W);
        carbon::long_list(ui, list.len(), |ui, i| {
            let key = match list[i] {
                Row::Heading(says) => {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(LIST_W, ROW_H), egui::Sense::hover());
                    let (font, ink) = (carbon::sans(carbon::LABEL), carbon::of(ui).text_secondary);
                    let at = rect.left_center() + egui::vec2(carbon::MENU_INSET, 1.0);
                    ui.painter().text(at, egui::Align2::LEFT_CENTER, says, font, ink);
                    seen.push((says.to_owned(), rect));
                    return;
                }
                Row::Series(key) => key,
            };
            let Some(ds) = app.dataset(key.file) else { return };
            let name = dialog::said(app, ds, key.file, key.series);
            let font = carbon::sans(carbon::BODY);
            let mut job = name.job(&font, Color32::PLACEHOLDER);
            // The dot of its plot is where its name would begin.
            let dot = app.swatch(key).filter(|_| app.pane.model.contains(key));
            if let (Some(_), Some(first)) = (dot, job.sections.first_mut()) {
                first.leading_space = 16.0;
            }
            let mut picked = None;
            let option = carbon::option(ui, &mut picked, Some(key), job);
            if let Some(dot) = dot {
                let at = option.rect.left_center() + egui::vec2(carbon::MENU_INSET + 4.0, 0.0);
                dot.dot(ui.painter(), at, 4.0);
            }
            seen.push((name.text().to_owned(), option.rect));
            if picked == Some(key) {
                acts.push(Action::AddToMap(vec![key]));
            }
        });
    });
}

/// The series that can be put beside a path, of those whose names have `query` in them: those
/// that are plotted, and the others.
fn rows(app: &App, path: &PathKey, query: &str) -> Vec<Row> {
    let pattern = Pattern::new(query, false);
    let on_map = app.geo.on_map();
    let fits = |key: &SeriesKey| {
        let said = || app.info(*key).map(|s| pattern.matches(&s.name));
        app.plottable(*key)
            && !on_map.contains(key)
            && (pattern.is_empty() || said() == Some(true))
            && app.path_of(*key).as_ref() == Some(path)
    };
    let plotted: Vec<SeriesKey> = app.pane.model.plotted().filter(fits).collect();
    let mut others: Vec<SeriesKey> = Vec::new();
    // What scripts made of its series was recorded where they were.
    let results = app.post.results.iter().map(|d| d.id).filter(|&id| app.root(id) == path.file);
    for file in std::iter::once(path.file).chain(results) {
        let Some(ds) = app.dataset(file) else { continue };
        let all = ds.series.iter().map(|s| SeriesKey { file, series: s.id });
        others.extend(all.filter(|key| !app.pane.model.contains(*key)).filter(fits));
    }
    let part = |says, keys: Vec<SeriesKey>| {
        let heading = (!keys.is_empty()).then_some(Row::Heading(says));
        heading.into_iter().chain(keys.into_iter().map(Row::Series))
    };
    part("In the plots", plotted).chain(part("Others", others)).collect()
}

/// What the button of a path is known by.
pub fn button_id(path: &PathKey) -> Id {
    Id::unique(("path settings", path.file, path.channels.clone()))
}
