//! The dialog that asks which channels of a file say where it was: over the map while a plotted
//! series has no position, in the Issues of the right panel, and there beside the time to change
//! it later. It is the same one everywhere, and what is picked in one place is picked in the
//! others.

use std::sync::Arc;

use egui::{Rect, RichText, Ui, Vec2};
use tsmodel::{Dataset, SeriesId, TimeBaseId};

use super::{guess, Channels, Kind, PathState};
use crate::app::{Action, App};
use crate::carbon::{self, Button, Dropdown, Hint, Icon, Severity, Size};
use crate::files::{FileId, SeriesKey};
use crate::names::Name;
use crate::search::Pattern;
use crate::tr;
use crate::typeahead::{self, Best, Keys};
use crate::units;

/// The size of what it says, that of the right panel.
const TEXT: f32 = 13.0;
/// A field is no wider than this, however much room there is.
const WIDEST: f32 = 320.0;
const FIELD_H: f32 = 24.0;

/// What is picked for a time, until it is set.
pub struct Edit {
    pub kind: Kind,
    /// The channels of x and of y that are added up, for each kind: one picked in the other kind
    /// is there again when that is.
    picks: [[Vec<Option<SeriesId>>; 2]; 2],
    /// Set it for the other times that have the same, or none, too.
    others: bool,
    query: String,
    /// The list that is open, of whichever editor.
    open: Option<egui::Id>,
    /// The channels a list that is open offers, and what it was made for.
    list: Option<(ListOf, Arc<Vec<SeriesId>>)>,
}

/// What the entries of a list go by.
#[derive(Clone, PartialEq)]
struct ListOf {
    generation: u64,
    /// How often an alias changed.
    aliases: u64,
    query: String,
    kind: Kind,
    axis: usize,
    /// The time of the channel it is added to.
    with: Option<TimeBaseId>,
}

/// Where an editor drew its widgets, for the tests.
#[derive(Clone, Debug, Default)]
pub struct Geom {
    /// All of it.
    pub rect: Option<Rect>,
    /// What picks a kind, in the order of [`Kind::ALL`].
    pub kinds: Vec<Rect>,
    /// The fields of x and of y.
    pub fields: [Vec<Rect>; 2],
    /// What adds another to them.
    pub add: [Option<Rect>; 2],
    pub others: Option<Rect>,
    /// The button that sets it, and whether it can be clicked.
    pub set: Option<(Rect, bool)>,
    /// What takes away the one there is.
    pub remove: Option<Rect>,
    /// The entries in sight of the list that is open.
    pub options: Vec<(SeriesId, Rect)>,
}

/// The editors of the last frame: that on the map, and that in the right panel.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub map: Option<Geom>,
    pub panel: Option<Geom>,
}

/// A kind's place in [`Kind::ALL`].
pub(super) fn index(kind: Kind) -> usize {
    usize::from(kind == Kind::Plane)
}

/// What the channels of either kind of position likely are, or those that `is` has.
fn likely(
    app: &App,
    ds: &Dataset,
    file: FileId,
    time: TimeBaseId,
    is: Option<&Channels>,
) -> [Option<Channels>; 2] {
    let unit = |s: &tsmodel::SeriesInfo| app.unit_of(SeriesKey { file, series: s.id }).into_owned();
    Kind::ALL.map(|kind| match is {
        Some(is) if is.kind == kind => Some(is.clone()),
        _ => guess::guess_by(ds, time, kind, app.terms.of(kind), unit),
    })
}

/// Of two kinds the one that the user has said what it is called in, or else the first.
fn first<'a>(app: &App, found: &'a [Option<Channels>; 2]) -> Option<&'a Channels> {
    let said = |c: &&Channels| app.terms.of(c.kind).iter().any(|terms| !terms.is_empty());
    let mut likely = found.iter().flatten();
    likely.clone().find(said).or_else(|| likely.next())
}

impl App {
    /// The channels that likely say where a file was at one of its times, by their names and units.
    pub(crate) fn likely_position(&self, file: FileId, time: TimeBaseId) -> Option<Channels> {
        first(self, &likely(self, self.dataset(file)?, file, time, None)).cloned()
    }
}

impl Edit {
    /// What there is to begin with: the position the time has, or what is likely one.
    fn new(app: &App, ds: &Dataset, file: FileId, time: TimeBaseId) -> Edit {
        let is = app.position(file, time).map(|c| (**c).clone());
        let found = likely(app, ds, file, time, is.as_ref());
        let first = first(app, &found).map_or(Kind::LatLon, |c| c.kind);
        let picks = found.map(|found| match found {
            Some(c) => [c.x, c.y].map(|ids| ids.into_iter().map(Some).collect()),
            None => [vec![None], vec![None]],
        });
        let kind = is.map_or(first, |c| c.kind);
        Edit { kind, picks, others: true, query: String::new(), open: None, list: None }
    }

    /// What is picked, once there is something for x and for y.
    fn channels(&self) -> Option<Channels> {
        let [x, y] = &self.picks[index(self.kind)];
        let all = |ids: &Vec<Option<SeriesId>>| ids.iter().copied().collect::<Option<Vec<_>>>();
        Some(Channels { kind: self.kind, x: all(x)?, y: all(y)? })
    }

    /// The channels there are to pick from for `of`: those whose names are searched for, those
    /// that are likely first.
    fn list(&mut self, app: &App, ds: &Dataset, file: FileId, of: ListOf) -> Arc<Vec<SeriesId>> {
        if let Some((was, list)) = &self.list {
            if *was == of {
                return list.clone();
            }
        }
        let pattern = Pattern::new(&of.query, false);
        let fits = |s: &&tsmodel::SeriesInfo| {
            guess::possible(s)
                && of.with.is_none_or(|time| s.time_base == time)
                && (pattern.is_empty()
                    || app.finds(&pattern, SeriesKey { file, series: s.id }, &s.name))
        };
        let mut likely = guess::Likely::with(of.kind, app.terms.of(of.kind));
        let mut found: Vec<(u8, SeriesId)> = ds
            .series
            .iter()
            .filter(fits)
            .map(|s| {
                let unit = app.unit_of(SeriesKey { file, series: s.id });
                (likely.rank(&s.name, &unit, of.axis, of.with.is_some()), s.id)
            })
            .collect();
        found.sort_by_key(|(rank, _)| *rank);
        let list = Arc::new(found.into_iter().map(|(_, id)| id).collect::<Vec<_>>());
        self.list = Some((of, list.clone()));
        list
    }
}

/// A channel as the fields and the lists say it: its name and its unit, and the group it is in
/// where a file has several.
pub(super) fn said(app: &App, ds: &Dataset, file: FileId, series: SeriesId) -> Name {
    let key = SeriesKey { file, series };
    let name = app.series_name(key).with(&units::in_brackets(app.unit_of(key).label()));
    let group = ds.series(series).and_then(|s| ds.group(s.group?));
    match group.filter(|_| ds.groups.len() > 1) {
        Some(group) => name.with(" · ").with(&group.name),
        None => name,
    }
}

/// The fields that say where a file was at one of its times, and the button that sets it.
/// `place` tells the editors of a window apart.
pub fn editor(
    ui: &mut Ui,
    app: &mut App,
    place: &str,
    file: FileId,
    time: TimeBaseId,
) -> Option<Geom> {
    let ds = app.dataset(file).cloned()?;
    let mut edit = match app.geo.edits.remove(&(file, time)) {
        Some(edit) => edit,
        None => Edit::new(app, &ds, file, time),
    };
    let mut geom = Geom::default();
    let top = ui.cursor().min;
    ui.push_id((place, file, time.0), |ui| {
        fields(ui, app, &ds, file, &mut edit, &mut geom);
        let others = app.alike(file, time);
        if others > 0 {
            ui.add_space(4.0);
            let tick = tr!("map-others", n = others);
            let tick = carbon::checkbox(ui, &mut edit.others, tick);
            geom.others = Some(tick.rect);
            tick.hint(match app.position(file, time) {
                Some(_) => tr!("map-others-same"),
                None => tr!("map-others-without"),
            });
        }
        ui.add_space(8.0);
        let channels = edit.channels();
        let changed = channels.as_ref() != app.position(file, time).map(|c| &**c);
        let ready = channels.is_some() && changed;
        let others = edit.others && others > 0;
        ui.horizontal(|ui| {
            let set =
                ui.add_enabled(ready, Button::primary(tr!("map-set-position")).size(Size::Xs));
            geom.set = Some((set.rect, ready));
            if set.clicked() {
                app.act(Action::SetPosition(file, time, channels, others));
            }
            if app.position(file, time).is_some() {
                let remove = ui.add(Button::ghost(tr!("kpi-remove")).size(Size::Xs));
                geom.remove = Some(remove.rect);
                if remove.hint(tr!("map-remove-position.hint")).clicked() {
                    app.act(Action::SetPosition(file, time, None, others));
                }
            }
        });
    });
    geom.rect = Some(Rect::from_min_max(top, ui.min_rect().max));
    app.geo.edits.insert((file, time), edit);
    Some(geom)
}

/// The kind, and the channels of both of its axes.
fn fields(ui: &mut Ui, app: &App, ds: &Dataset, file: FileId, edit: &mut Edit, geom: &mut Geom) {
    for (kind, text, hint) in [
        (Kind::LatLon, tr!("map-kind-geo"), tr!("map-kind-geo.hint")),
        (Kind::Plane, tr!("map-kind-plane"), tr!("map-kind-plane.hint")),
    ] {
        let radio = carbon::radio_value(ui, &mut edit.kind, kind, text);
        geom.kinds.push(radio.rect);
        radio.hint(hint);
    }
    let kind = edit.kind;
    // The latitude is said before the longitude, and x before y.
    let axes = if kind == Kind::LatLon { [1, 0] } else { [0, 1] };
    for axis in axes {
        ui.add_space(6.0);
        let width = ui.available_width().min(WIDEST);
        ui.allocate_ui_with_layout(
            Vec2::new(width, 20.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(width);
                let name = kind.axes()[axis];
                ui.label(carbon::key(ui, name));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let add = carbon::icon_button(ui, Icon::Add, 20.0);
                    geom.add[axis] = Some(add.rect);
                    let hint = match kind {
                        Kind::LatLon => tr!("map-add-channel-geo"),
                        Kind::Plane => tr!("map-add-channel-plane"),
                    };
                    if add.hint(hint).clicked() {
                        edit.picks[index(kind)][axis].push(None);
                    }
                });
            },
        );
        let mut gone = None;
        for i in 0..edit.picks[index(kind)][axis].len() {
            let several = edit.picks[index(kind)][axis].len() > 1;
            ui.allocate_ui_with_layout(
                Vec2::new(width, FIELD_H),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let width = if several { width - FIELD_H - 4.0 } else { width };
                    channel(ui, app, ds, file, edit, (axis, i), width, geom);
                    if several
                        && carbon::icon_button(ui, Icon::Close, FIELD_H)
                            .hint(tr!("map-leave-out"))
                            .clicked()
                    {
                        gone = Some(i);
                    }
                },
            );
            ui.add_space(2.0);
        }
        if let Some(i) = gone {
            edit.picks[index(kind)][axis].remove(i);
        }
    }
}

/// The field of one channel, and the list it opens: searched by typing.
#[allow(clippy::too_many_arguments)]
fn channel(
    ui: &mut Ui,
    app: &App,
    ds: &Dataset,
    file: FileId,
    edit: &mut Edit,
    (axis, i): (usize, usize),
    width: f32,
    geom: &mut Geom,
) {
    let kind = edit.kind;
    let picks = &edit.picks[index(kind)][axis];
    let was = picks[i];
    let mut picked = was;
    // What is added to another has to have its times.
    let first = picks[0].filter(|_| i > 0);
    let with = first.and_then(|id| Some(ds.series(id)?.time_base));
    let font = carbon::sans(TEXT);
    let set = |name: Name| name.job(&font, egui::Color32::PLACEHOLDER);
    let shown = match was {
        Some(id) => set(said(app, ds, file, id)),
        None => set(Name::plain(tr!("map-pick-channel"))),
    };
    let field = Dropdown::new(("channel", axis, i), shown).width(width).height(FIELD_H);
    let mut options = Vec::new();
    let me = ui.scope_id().with((axis, i));
    let mut open = false;
    let mut query = edit.query.clone();
    let fresh = edit.open != Some(me);
    let head = |ui: &mut Ui| {
        let mut keys = Keys::take(ui, me);
        let hint = tr!("map-search-channels");
        let search = keys.search(ui, &mut query, "channel query", hint, 32.0);
        if fresh {
            // It has just been opened, to be typed in at once.
            search.request_focus();
        }
        (keys, query)
    };
    let field = field.font(TEXT).show_under(ui, head, |ui, (keys, query)| {
        open = true;
        edit.open = Some(me);
        edit.query.clone_from(&query);
        let pattern = Pattern::new(&query, false);
        let (generation, aliases) = (app.generation, app.aliases.changes());
        let of = ListOf { generation, aliases, query, kind, axis, with };
        let list = edit.list(app, ds, file, of);
        if list.is_empty() {
            carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, tr!("map-no-channel"))));
        }
        let lit = keys.over(ui, &edit.query, list.len(), Best::First, |_| true);
        typeahead::rows(ui, list.len(), &lit, |ui, k, lit| {
            let id = list[k];
            let name = said(app, ds, file, id);
            let (kind, marks) = app.found_as(&pattern, SeriesKey { file, series: id }, &name);
            let job = typeahead::job(ui, &name, &marks, TEXT);
            let kind = (!pattern.is_empty()).then_some(kind);
            let option = typeahead::entry(ui, job, kind, [picked == Some(id), lit]);
            options.push((id, option.rect));
            if option.clicked() {
                picked = Some(id);
            }
        });
        if let Some(k) = lit.chosen {
            picked = Some(list[k]);
            ui.close();
        }
    });
    if !open && edit.open == Some(me) {
        edit.open = None;
        edit.query.clear();
        typeahead::forget(ui, me);
    }
    geom.fields[axis].push(field.rect);
    geom.options.extend(options);
    match was {
        Some(id) => field.hint(said(app, ds, file, id)),
        None => {
            let of = match (kind, axis) {
                (Kind::LatLon, 0) => "lon",
                (Kind::LatLon, _) => "lat",
                (Kind::Plane, 0) => "x",
                (Kind::Plane, _) => "y",
            };
            field.hint(tr!("map-channel-with", axis = of))
        }
    };
    if picked == was {
        return;
    }
    edit.query.clear();
    edit.picks[index(kind)][axis][i] = picked;
    if i == 0 {
        // What was added to another that has other times cannot be added to this one.
        let time = |id: SeriesId| ds.series(id).map(|s| s.time_base);
        let own = picked.and_then(time);
        for rest in edit.picks[index(kind)][axis].iter_mut().skip(1) {
            *rest = rest.filter(|&id| time(id) == own);
        }
    }
}

/// A time of a file some series have that are plotted or on the map, that are not drawn beside the map.
pub struct Missing {
    pub file: FileId,
    pub time: TimeBaseId,
    pub series: Vec<SeriesKey>,
    /// What is wrong with the position it has, if it has one.
    pub failure: Option<String>,
}

/// The times without a position, in the order of the plots.
pub fn missing(app: &App) -> Vec<Missing> {
    let mut out: Vec<Missing> = Vec::new();
    for key in app.shown_series() {
        let Some((file, time)) = app.time_of(key).filter(|_| app.unplaced(key).is_some()) else {
            continue;
        };
        if let Some(m) = out.iter_mut().find(|m| (m.file, m.time) == (file, time)) {
            m.series.push(key);
            continue;
        }
        out.push(Missing { file, time, series: vec![key], failure: failure(app, key) });
    }
    out
}

/// What is wrong with the position of a series, if it has one.
pub fn failure(app: &App, key: SeriesKey) -> Option<String> {
    match app.geo.state(&app.path_of(key)?) {
        Some(PathState::Failed(why)) => Some(why.clone()),
        _ => None,
    }
}

/// What is said over the fields: that there is no position, or why the one there is will not do.
pub fn notice(ui: &mut Ui, failure: Option<&str>, says: &Name) {
    let title = match failure {
        Some(_) => tr!("map-position-bad"),
        None => tr!("map-position-none"),
    };
    carbon::notification(ui, Severity::Error, |ui| {
        ui.label(RichText::new(title).font(carbon::semibold(TEXT)));
        if let Some(why) = failure {
            ui.add(egui::Label::new(format!("{why}.")).wrap());
        }
        let ink = egui::Color32::PLACEHOLDER;
        ui.add(egui::Label::new(says.job(&carbon::sans(TEXT), ink)).wrap());
    });
}

/// The dialog on the map, for the first of the times without a position.
pub fn on_map(ui: &mut Ui, app: &mut App, missing: &[Missing]) {
    let Some(first) = missing.first() else { return };
    ui.style_mut().text_styles.insert(egui::TextStyle::Body, carbon::sans(TEXT));
    ui.style_mut().text_styles.insert(egui::TextStyle::Button, carbon::sans(TEXT));
    ui.spacing_mut().item_spacing.y = 2.0;
    let names: Vec<Name> = first.series.iter().map(|&key| app.series_name(key)).collect();
    let of = app.file_name(first.file);
    let id = if names.len() == 1 { "map-not-drawn-one" } else { "map-not-drawn-many" };
    let says = Name::filled(id, &[("it", &Name::list(&names, 3)), ("file", &of)]);
    notice(ui, first.failure.as_deref(), &says);
    ui.add_space(8.0);
    ui.add(egui::Label::new(tr!("map-which")).wrap());
    ui.add_space(4.0);
    app.geo.last.map = editor(ui, app, "map", first.file, first.time);
    if missing.len() > 1 {
        ui.add_space(4.0);
        let more = tr!("map-more-to-come", n = missing.len() - 1);
        ui.label(RichText::new(more).size(carbon::LABEL).color(carbon::of(ui).text_helper));
    }
}
