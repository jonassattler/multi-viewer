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
use crate::tr;
use crate::typeahead::{self, Best, Keys};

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
        let item = carbon::submenu(ui, tr!("map-path-color"), swatch, |ui| {
            colours(ui, app, path, colour, &mut acts, seen);
        });
        seen.push((tr!("map-path-color").to_owned(), item.rect));
        let item = carbon::submenu(ui, tr!("map-add-series"), None, |ui| {
            add(ui, app, path, find, &mut acts, seen);
        });
        seen.push((tr!("map-add-series").to_owned(), item.rect));
        let on_map = app.geo.on_map().iter().copied();
        let those: Vec<SeriesKey> =
            on_map.filter(|&key| app.path_of(key).as_ref() == Some(path)).collect();
        if those.is_empty() {
            return;
        }
        carbon::menu_divider(ui);
        carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, tr!("map-on-the-map"))));
        for key in those {
            let name = app.label(key);
            let text = crate::plot_header::in_menu(ui, &name);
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
    let off = carbon::menu_item(ui, tr!("tree-off-map"));
    seen.push((tr!("tree-off-map").to_owned(), off.rect));
    let hint = match app.pane.model.contains(key) {
        true => tr!("map-off-stays"),
        false => tr!("map-off-gone"),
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
    let own = carbon::submenu(ui, tr!("plots-custom"), custom, |ui| {
        carbon::in_menu(ui, |ui| {
            let mut colour = colour;
            let opaque = egui::color_picker::Alpha::Opaque;
            // As wide as the numbers over it.
            ui.spacing_mut().slider_width = 200.0;
            if egui::color_picker::color_picker_color32(ui, &mut colour, opaque) {
                acts.push(Action::SetPathColour(path.clone(), LineColour::Custom(colour)));
            }
            seen.push((tr!("plots-custom-color").to_owned(), ui.min_rect()));
        });
    });
    seen.push((tr!("plots-custom").to_owned(), own.rect));
    carbon::menu_divider(ui);
    let dark = usize::from(app.dark);
    for (i, (name, c)) in carbon::PATH_NAMES[dark].into_iter().zip(carbon::PATHS[dark]).enumerate()
    {
        let name = carbon::colour_name(name);
        let item = carbon::menu_colour(ui, &name, c, place == Some(i));
        seen.push((name, item.rect));
        if item.hint(tr!("map-color-taken.hint")).clicked() {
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
    carbon::on_layer(ui);
    let now = ui.ctx().cumulative_frame_nr();
    let fresh = std::mem::replace(&mut find.open, now) + 1 < now;
    let id = Id::unique("series to add");
    if fresh {
        typeahead::forget(ui, id);
    }
    let mut keys = Keys::take(ui, id);
    let hint = tr!("map-search-series");
    let search = keys.search(ui, &mut find.query, "series query", hint, 32.0);
    seen.push((hint.to_owned(), search.rect));
    if fresh {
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
            true => tr!("map-all-on-map"),
            false => tr!("map-no-series"),
        };
        carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, says)));
    }
    let pattern = Pattern::new(&find.query, false);
    let is_series = |i: usize| matches!(list[i], Row::Series(_));
    let lit = keys.over(ui, &find.query, list.len(), Best::First, is_series);
    if let Some(Row::Series(key)) = lit.chosen.map(|i| list[i]) {
        acts.push(Action::AddToMap(vec![key]));
    }
    ui.spacing_mut().button_padding.x = carbon::MENU_INSET;
    ui.spacing_mut().interact_size.y = ROW_H;
    egui::ScrollArea::vertical().max_height(LIST_H).id_salt("series to add").show(ui, |ui| {
        ui.set_min_width(LIST_W);
        typeahead::rows(ui, list.len(), &lit, |ui, i, lit| {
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
            let (kind, marks) = app.found_as(&pattern, key, &name);
            let mut job = typeahead::job(ui, &name, &marks, carbon::BODY);
            // The dot of its plot is where its name would begin.
            let dot = app.swatch(key).filter(|_| app.pane.model.contains(key));
            if let (Some(_), Some(first)) = (dot, job.sections.first_mut()) {
                first.leading_space = 16.0;
            }
            let kind = (!pattern.is_empty()).then_some(kind);
            let option = typeahead::suggestion(ui, job, kind, lit);
            if let Some(dot) = dot {
                let at = option.rect.left_center() + egui::vec2(carbon::MENU_INSET + 4.0, 0.0);
                dot.dot(ui.painter(), at, 4.0);
            }
            seen.push((name.text().to_owned(), option.rect));
            if option.clicked() {
                acts.push(Action::AddToMap(vec![key]));
            }
        });
    });
}

/// The series that can be put beside a path, of those `query` finds: those that are plotted, and
/// the others.
fn rows(app: &App, path: &PathKey, query: &str) -> Vec<Row> {
    let pattern = Pattern::new(query, false);
    let on_map = app.geo.on_map();
    let fits = |key: &SeriesKey| {
        let said = || app.info(*key).map(|s| app.finds(&pattern, *key, &s.name));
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
    part(tr!("map-in-plots"), plotted).chain(part(tr!("map-others-heading"), others)).collect()
}

/// What the button of a path is known by.
pub fn button_id(path: &PathKey) -> Id {
    Id::unique(("path settings", path.file, path.channels.clone()))
}
