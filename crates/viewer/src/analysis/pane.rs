//! A page of the Analysis tab as it is drawn, and what is done to it with the mouse.
//!
//! Every plot of a page is one or more figures, each a [`crate::figure`] as those over time are,
//! with its own window along x. Those over the same -- the same unit on the same scale -- are moved
//! and zoomed together while the page has them linked, and so are the plots of a group with one x
//! axis; those with an x axis each in one window are moved by themselves, all of them at once. A
//! heat map always has a figure to itself. Under each is what made it, in the colour of the category
//! of its script.
//!
//! What is dragged is dropped beside a plot, on its edges, to split its room; on its middle, to be
//! one group with it; at the edge of the page, to be beside all there is; and on the name of a
//! tab, which opens if it is held there.

use std::collections::{HashMap, HashSet};

use egui::text::LayoutJob;
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense, Stroke, Ui,
    UiBuilder, Vec2,
};
use plotcore::Figure;
use plotcore_egui::Strokes;

use super::axes::{named, Along};
use super::layout::{Divider, Page, PageId, Pages, Place, Refused, Side, LEAST};
use super::tabs::{self, Bar};
use super::Act;
use crate::app::{Action, App, Selection, SeriesData};
use crate::carbon::{self, Hint};
use crate::controls::{self, Axes, Snap};
use crate::cursor::{Line, Note};
use crate::export::picture::{Across, LineLook, Plot as Pictured, Row as PicturedRow, Subject};
use crate::figure::{
    boxes_in, build_cost, crossed, fit_shown, free_axes, hairs, in_time, line_of, make, new_fig,
    overlay, paint_band_marks, paint_marks, recipe, same_window, say, series_at, show_x, signature,
    time_in, told_at, view_of, x_between, Dress, Fig, LineRecipe, Look, Made, Makers, Named, OwnX,
    Paint, RowId, RowRects, Said, Samples, Told, BUILD_BUDGET_NS, GUTTERS, INLINE_NS,
};
use crate::files::{FileId, SeriesKey};
use crate::highlights;
use crate::layout::{Dragged, GroupMode, Item, ItemId};
use crate::names::Name;
use crate::pane::{in_line, settled, Ink, BAR_GAP, BAR_H, GROUP_EDGE, HEADER_H, MARGIN, ROW_GAP};
use crate::plot_header::{self, paint_dragged, paint_target, plot_menu, Drag, Held, ItemRects};
use crate::post::{ScriptKind, Shape};
use crate::text;

/// The line under a figure that says what made it.
const CAPTION_H: f32 = 20.0;
/// How near to the edge of a page something is dropped to be beside all of it.
const EDGE: f32 = 16.0;
/// The part of a plot at each of its sides where something is dropped beside it.
const QUARTER: f32 = 0.25;
/// How long something is held over the name of a tab until that opens, in seconds.
const HOLD: f64 = 0.6;

/// Which plots have one window along x.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Moves {
    /// This one alone.
    Alone(RowId),
    /// All of a group that are over the same.
    Group(ItemId, Scale),
    /// All of a page.
    Page(PageId, Scale),
}

/// What is along an x axis -- [`super::axes::Along::quantity`] -- and whether that is logarithmic.
type Scale = ((bool, String), bool);

/// One figure of a page: the series in it, and on what axes they are.
struct Plot {
    row: RowId,
    members: Vec<SeriesKey>,
    shared: Option<GroupMode>,
    moves: Moves,
    /// What its x axis is of; with one for each line, what that of the first is of.
    over: Scale,
    axes: Named,
}

impl Plot {
    /// What the x axis of one of its series is of.
    fn over(&self, app: &App, key: SeriesKey) -> Scale {
        match self.axes.own(key) {
            Some(_) => (app.x_axis(key).quantity(), self.over.1),
            None => self.over.clone(),
        }
    }
}

/// The window of those that move together, before and after a hand moved it in one of them.
struct Moved {
    moves: Moves,
    from: [f64; 2],
    to: [f64; 2],
    log: bool,
}

/// Where what is dragged would go, and whether it can.
#[derive(Clone, Debug, PartialEq)]
pub struct Aim {
    pub page: PageId,
    pub place: Place,
    pub refused: Option<Refused>,
}

/// Where everything was drawn last frame.
#[derive(Clone, Debug)]
pub struct Geometry {
    /// The page, without the bar over it.
    pub area: Rect,
    pub bar: tabs::Rects,
    pub items: Vec<ItemRects>,
    /// What is said under each figure, and where.
    pub captions: Vec<(RowId, String, Rect)>,
    pub dividers: Vec<Divider>,
    /// The cursors: that of the plot under the pointer, then with Multi Cursor the others'.
    pub cursors: Vec<Said>,
    /// The items of the menus that are open.
    pub menu: Vec<(String, Rect)>,
    /// The highlight under the pointer, by its result and its number in that.
    pub highlight: Option<(FileId, usize)>,
    /// The figure under the pointer, which keeps its y.
    pub pointed: Option<RowId>,
}

impl Default for Geometry {
    fn default() -> Geometry {
        Geometry {
            area: Rect::NOTHING,
            bar: tabs::Rects::default(),
            items: Vec::new(),
            captions: Vec::new(),
            dividers: Vec::new(),
            cursors: Vec::new(),
            menu: Vec::new(),
            highlight: None,
            pointed: None,
        }
    }
}

impl Geometry {
    pub fn rows(&self) -> impl Iterator<Item = &RowRects> {
        self.items.iter().flat_map(|i| i.rows.iter())
    }
}

#[derive(Default)]
pub struct AnalysisState {
    pub pages: Pages,
    bar: Bar,
    figs: HashMap<RowId, Fig>,
    /// The part of x that is shown, where that is not all of it.
    windows: HashMap<Moves, [f64; 2]>,
    pub drag: Option<Drag>,
    pub aim: Option<Aim>,
    /// The tab something is held over, and since when.
    over_tab: Option<(PageId, f64)>,
    pub last: Geometry,
    /// Where a button went down for a drag that plotcore is to have.
    pressed: controls::Pressed,
    /// The x window as that drag began.
    dragged_from: Option<(RowId, [f64; 2])>,
    makers: Makers,
    /// Figures whose lines are to be made again, left for a later frame or being made.
    waiting: usize,
}

/// The figures of a group or a plot, and which series are in each: those that share a window, and
/// one for each that does not. A heat map is no line among others.
pub fn rows_of(app: &App, item: &Item) -> Vec<(RowId, Vec<SeriesKey>)> {
    let row = |member| RowId { item: item.id, member };
    if !item.is_group() {
        return vec![(row(None), item.members.clone())];
    }
    let apart = |key: &SeriesKey| item.mode == GroupMode::Separate || app.is_grid(*key);
    let (apart, together): (Vec<_>, Vec<_>) = item.members.iter().copied().partition(apart);
    let first = (!together.is_empty()).then(|| (row(None), together));
    first.into_iter().chain(apart.into_iter().map(|key| (row(Some(key)), vec![key]))).collect()
}

/// What an axis is called that several series are on: as each of them has it, or else their unit,
/// if at least that is the same.
fn common(mut all: impl Iterator<Item = (String, String)>) -> String {
    let Some((label, unit)) = all.next() else { return String::new() };
    let (mut same, mut alike) = (true, true);
    for (l, u) in all {
        same &= l == label && u == unit;
        alike &= u == unit;
    }
    match (same, alike) {
        (true, _) => named(&label, &unit),
        (false, true) => unit,
        (false, false) => String::new(),
    }
}

fn plots_of(app: &App, page: &Page, item: &Item) -> Vec<Plot> {
    let plot = |(row, members): (RowId, Vec<SeriesKey>)| {
        let along: Vec<_> = members.iter().map(|&key| app.x_axis(key)).collect();
        let log = app.logs(item, &members);
        let over = (along[0].quantity(), log[0]);
        // An x axis each, in one window: what that shows is a part of each of them.
        let each = item.x_mode == GroupMode::Shared && members.len() > 1;
        let alone = each || (item.is_group() && item.x_mode == GroupMode::Separate);
        let moves = match (alone, page.linked) {
            (true, _) => Moves::Alone(row),
            (false, true) => Moves::Page(page.id, over.clone()),
            (false, false) => Moves::Group(item.id, over.clone()),
        };
        // Written as a clock, a time says itself what it is in.
        let as_clock = |time: bool| time && !app.settings.only_seconds;
        let called = |clock: bool, x: String| if clock { "Time".to_owned() } else { x };
        let own = |(&key, x): (&SeriesKey, &Along)| {
            let clock = as_clock(x.time);
            OwnX { key, x: called(clock, x.name()), clock, time: x.time }
        };
        let own: Vec<OwnX> = match each {
            true => members.iter().zip(&along).map(own).collect(),
            false => Vec::new(),
        };
        let time = match each {
            true => along.iter().any(|x| x.time),
            false => along.iter().all(|x| x.time),
        };
        let clock = !each && as_clock(time);
        let x = match each {
            true => String::new(),
            false => common(along.iter().map(|x| (x.label.clone(), x.unit.clone()))),
        };
        Plot {
            row,
            shared: (members.len() > 1).then_some(item.mode),
            moves,
            over,
            axes: Named { x: called(clock, x), log, clock, time, own },
            members,
        }
    };
    rows_of(app, item).into_iter().map(plot).collect()
}

/// What made the series of a figure, each once: what it says, of what category, and which it is.
fn made_by(app: &App, members: &[SeriesKey]) -> Vec<(String, ScriptKind, SeriesKey)> {
    let mut out: Vec<(String, ScriptKind, SeriesKey)> = Vec::new();
    for &key in members {
        let Some(d) = app.result(key.file) else { continue };
        let says = d.caption(app.settings.only_seconds);
        if out.iter().all(|(other, ..)| *other != says) {
            out.push((says, d.kind, key));
        }
    }
    out
}

impl AnalysisState {
    /// How large a page is, once one was drawn.
    pub(crate) fn room(&self) -> Option<Vec2> {
        Some(self.last.area.size()).filter(|size| size.min_elem() > 1.0)
    }

    /// Whether figures still wait for their lines.
    pub fn building(&self) -> bool {
        self.waiting > 0
    }

    pub fn start_drag(&mut self, drag: Drag) {
        self.drag = Some(drag);
        self.aim = None;
        self.over_tab = None;
    }

    /// The figure of a row, for tests.
    pub fn figure(&self, row: RowId) -> Option<&Figure> {
        self.figs.get(&row).map(|f| &f.view.figure)
    }

    pub fn scene(&self, row: RowId) -> Option<&plotcore::Scene> {
        self.figs.get(&row).and_then(|f| f.view.last_scene())
    }

    /// The row a series is drawn in on the page that is open.
    pub fn row_of(&self, app: &App, key: SeriesKey) -> Option<RowId> {
        let page = self.pages.active();
        let rows = |item: &Item| rows_of(app, item);
        let all = page.items().into_iter().flat_map(rows).collect::<Vec<_>>();
        all.into_iter().find(|(_, members)| members.contains(&key)).map(|(row, _)| row)
    }

    /// Have the plots of a page that are over the same move together, or each by itself, which then
    /// shows what it did.
    pub(crate) fn link(&mut self, id: PageId, yes: bool) {
        if let Some(page) = self.pages.page_mut(id) {
            page.linked = yes;
        }
        // Each goes on from where it was, as the next frame finds in its figure.
        self.windows.retain(|moves, _| !matches!(moves, Moves::Page(page, _) if *page == id));
        let items: HashSet<ItemId> = match self.pages.page(id) {
            Some(page) => page.items().into_iter().map(|item| item.id).collect(),
            None => return,
        };
        if yes {
            self.windows.retain(|moves, _| match moves {
                Moves::Group(item, _) => !items.contains(item),
                _ => true,
            });
        }
        for (row, fig) in &mut self.figs {
            fig.keeps = items.contains(&row.item);
        }
    }

    /// Show everything in every plot of the page that is open.
    pub(crate) fn fit_all(&mut self) {
        let page = self.pages.active();
        let items: HashSet<ItemId> = page.items().into_iter().map(|item| item.id).collect();
        let id = page.id;
        self.windows.retain(|moves, _| match moves {
            Moves::Alone(row) => !items.contains(&row.item),
            Moves::Group(item, _) => !items.contains(item),
            Moves::Page(page, _) => *page != id,
        });
        for (_, fig) in self.figs.iter_mut().filter(|(row, _)| items.contains(&row.item)) {
            let _ = fig.view.figure.reset_view();
            free_axes(fig);
        }
    }

    // --- pictures --------------------------------------------------------------------------------

    /// How large a plot of the page that is open is on the screen, without its header, or with none
    /// all of the page.
    pub(crate) fn drawn_size(&self, item: Option<ItemId>) -> Vec2 {
        let of = |id| self.last.items.iter().find(|it| it.id == id);
        let size = match item.and_then(of) {
            Some(it) => it.rect.size() - Vec2::new(0.0, HEADER_H),
            None => self.last.area.size(),
        };
        size.max(LEAST)
    }

    /// What there is to draw of some plots of the page that is open, as they are shown now.
    pub(crate) fn subject(&self, app: &App, items: &[ItemId]) -> Subject {
        let offsets = app.file_offsets(app.pane.align_starts);
        let page = self.pages.active();
        let there = page.items().into_iter().filter(|item| items.contains(&item.id));
        let plots: Vec<Pictured> = there
            .map(|item| {
                let rows = plots_of(app, page, item).into_iter();
                let rows = rows.map(|plot| self.pictured(app, plot, &offsets)).collect();
                Pictured { item: item.id, rows }
            })
            .collect();
        Subject {
            loading: plots.iter().flat_map(|p| &p.rows).any(|r| r.loading),
            plots,
            map: None,
            page: Some(page.clone()),
            x: None,
            whole: None,
            clock: !app.settings.only_seconds,
            drawing: app.settings.line_mode,
            units: app.settings.units_in_readout,
            pins: Vec::new(),
        }
    }

    fn pictured(&self, app: &App, plot: Plot, offsets: &HashMap<FileId, f64>) -> PicturedRow {
        let Plot { row, members, shared, axes, .. } = plot;
        let recipe = recipe(app, &members, shared, offsets);
        let fig = self.figs.get(&row).filter(|f| !f.lines.is_empty());
        let marked = |key| fig.is_some_and(|f| f.marked.contains_key(&key));
        let look = |l: &LineRecipe| LineLook::of(app, l.key, &l.unit, marked(l.key));
        let view = fig.map(|f| f.view.figure.view());
        let colours =
            |kind: ScriptKind| [false, true].map(|dark| kind.colour(carbon::tokens(dark)));
        let made_by = made_by(app, &members).into_iter();
        PicturedRow {
            id: row,
            built: signature(app, &members, shared, offsets),
            looks: recipe.lines.iter().map(look).collect(),
            recipe,
            y: view.map(|v| [v[2], v[3]]),
            own: fig.map(|f| f.own.clone()).unwrap_or_default(),
            weight: 1.0,
            groups: app.highlights_on(&members, axes.time, offsets),
            across: Some(Across {
                axes,
                whole: fig.and_then(|f| f.fit),
                shown: view.map(|v| [v[0], v[1]]),
            }),
            made_by: made_by.map(|(says, kind, _)| (says, colours(kind))).collect(),
            loading: members
                .iter()
                .any(|key| matches!(app.data.get(key), Some(SeriesData::Loading) | None)),
        }
    }

    // --- drawing ---------------------------------------------------------------------------------

    fn frame(&mut self, ui: &mut Ui, app: &App, acts: &mut Vec<Action>) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let offsets = app.file_offsets(app.pane.align_starts);
        self.last.menu.clear();
        self.last.highlight = None;

        // From edge to edge of the panel.
        let bar = Rect::from_min_size(full.min, Vec2::new(full.width(), BAR_H));
        let bar = bar.expand2(Vec2::new(MARGIN, 0.0));
        let held = self.drag.is_some();
        self.last.bar = self.bar.show(ui, app, &self.pages, bar, held, acts, &mut self.last.menu);
        let area = full.with_min_y(bar.bottom() + BAR_GAP);
        self.last.area = area;

        // What is on no page any more is gone.
        let pages = &self.pages;
        let gone: Vec<Fig> = self
            .figs
            .extract_if(|row, _| pages.item(row.item).is_none())
            .map(|(_, fig)| fig)
            .collect();
        if !gone.is_empty() {
            crate::app::let_go(gone);
        }
        let page = self.pages.active().clone();
        let plots: Vec<(Item, Vec<Plot>)> = page
            .items()
            .into_iter()
            .map(|item| (item.clone(), plots_of(app, &page, item)))
            .collect();
        self.make_figures(ui, app, &plots, &offsets);
        self.show_windows(app, &plots);

        let (rects, dividers) = page.lay(area);
        let mut items = self.places(app, &plots, &rects);
        self.show_items(ui, app, &plots, &mut items, &offsets, acts);
        let cursors = self.cursors(ui, app, &plots, &items, &offsets);
        plot_header::copied(ui, &items, acts);
        self.dividers(ui, &dividers, area);
        if items.is_empty() {
            let hint = if app.files.is_empty() {
                "Open files with Open… or drop them onto the window"
            } else {
                "Hover over a time series on the left and add a Derived Analysis, tick one that is \
                 there, or drag it here"
            };
            carbon::say_in(ui, area, hint);
        }
        self.last = Geometry { items, dividers, cursors, ..std::mem::take(&mut self.last) };
        self.drag_and_drop(ui, acts);
    }

    /// Have the figures of these be made of what their series are now, on their axes.
    fn make_figures(
        &mut self,
        ui: &Ui,
        app: &App,
        plots: &[(Item, Vec<Plot>)],
        offsets: &HashMap<FileId, f64>,
    ) {
        let ink = Ink::of(ui);
        let strokes = if app.settings.antialias { Strokes::Feathered } else { Strokes::Triangles };
        while let Ok(made) = self.makers.rx.try_recv() {
            self.makers.running.remove(&made.row);
            let Some(fig) = self.figs.get_mut(&made.row) else { continue };
            crate::app::let_go(std::mem::replace(&mut fig.view, view_of(made.figure)));
            fig.lines = made.lines;
            fig.built = Some(made.built);
            fig.paint = Some(made.look.paint);
            fig.made_again();
        }
        let mut built_now = 0u64;
        self.waiting = 0;
        for (item, plot) in plots.iter().flat_map(|(item, of)| of.iter().map(move |p| (item, p))) {
            let Plot { row, members, shared, axes, .. } = plot;
            let paint = Paint {
                dark: ui.visuals().dark_mode,
                drawing: app.settings.line_mode,
                clock: axes.clock,
                ground: if item.is_group() { ink.group } else { ink.ground },
                pane: ink.pane,
                crosshair: !by_time(app, members),
            };
            let label = members.iter().map(|&k| app.label(k)).collect::<Vec<_>>();
            let label = Name::joined(&label, ", ").to_string();
            let fig = self.figs.entry(*row).or_insert_with(|| new_fig(&label));
            fig.view.set_label(Some(label));
            fig.view.strokes = strokes;
            if fig.paint != Some(paint) {
                paint.apply(&mut fig.view.figure);
                fig.paint = Some(paint);
            }
            let sig = signature(app, members, *shared, offsets);
            if fig.built.as_ref() != Some(&sig) {
                let cost = build_cost(app, members);
                if self.makers.running.contains(row) {
                    self.waiting += 1;
                } else if cost > INLINE_NS {
                    let recipe = recipe(app, members, *shared, offsets);
                    let (tx, ctx) = (self.makers.tx.clone(), ui.ctx().clone());
                    let look = Look { paint, fit: None, x_view: None, size: None };
                    let row = *row;
                    let spawned =
                        std::thread::Builder::new().name("plot lines".into()).spawn(move || {
                            let mut figure = crate::figure::base_figure();
                            let lines = make(&mut figure, &recipe);
                            look.apply(&mut figure);
                            let _ = tx.send(Made { row, built: sig, figure, lines, look });
                            ctx.request_repaint();
                        });
                    match spawned {
                        Ok(_) => _ = self.makers.running.insert(row),
                        Err(_) => ui.ctx().request_repaint(),
                    }
                    self.waiting += 1;
                } else if built_now > 0 && built_now + cost > BUILD_BUDGET_NS {
                    // Next frame: this one has made enough lines.
                    ui.ctx().request_repaint();
                    self.waiting += 1;
                } else {
                    built_now += cost.max(1);
                    let recipe = recipe(app, members, *shared, offsets);
                    fig.lines = make(&mut fig.view.figure, &recipe);
                    fig.built = Some(sig);
                    fig.made_again();
                }
            }
            if fig.axes.as_ref() != Some(axes) {
                axes.apply(&mut fig.view.figure, &fig.lines);
                fig.axes = Some(axes.clone());
                fig.whole = None;
            }
            if fig.whole.is_none() && !fig.lines.is_empty() {
                // Of its own lines alone: nobody says yet what the others are over.
                let f = &mut fig.view.figure;
                let _ = f.set_number("fitXLow", f64::NAN);
                let _ = f.set_number("fitXHigh", f64::NAN);
                // Only a view that is set has plotcore look at how far the lines go now.
                let _ = f.set_view(0.0, 1.0, 0.0, 1.0);
                let _ = f.reset_view();
                let [x0, x1, ..] = f.view();
                fig.whole = Some([x0, x1]).filter(|w| w[0].is_finite() && w[1] > w[0]);
                fig.fit = None;
                fig.own.clear();
            }
            let colours: Vec<Dress> =
                fig.lines.iter().map(|&(key, _)| Dress::of(app, key)).collect();
            if colours != fig.colours {
                for ((_, line), dress) in fig.lines.iter().zip(&colours) {
                    dress.put_on(&mut fig.view.figure, *line);
                }
                fig.colours = colours;
            }
            // Over the time of the recording there are also those that are attached to that.
            fig.highlight(app.highlights_on(members, axes.time, offsets), app.dark);
        }
    }

    /// Have every figure show the part of x that it is to: all that those it moves with are over,
    /// or the window of it they were given.
    fn show_windows(&mut self, app: &App, plots: &[(Item, Vec<Plot>)]) {
        let all = || plots.iter().flat_map(|(_, plots)| plots);
        let mut wholes: HashMap<&Moves, [f64; 2]> = HashMap::new();
        for plot in all() {
            let Some(fig) = self.figs.get_mut(&plot.row) else { continue };
            let Some([a, b]) = fig.whole else { continue };
            let whole = wholes.entry(&plot.moves).or_insert([a, b]);
            *whole = [whole[0].min(a), whole[1].max(b)];
            // One that was unlinked goes on with what it shows, and so do those that were linked,
            // with what the first of them does.
            if std::mem::take(&mut fig.keeps) {
                let [x0, x1, ..] = fig.view.figure.view();
                if fig.fit.is_some_and(|fit| !same_window(fit, [x0, x1])) {
                    self.windows.entry(plot.moves.clone()).or_insert([x0, x1]);
                }
            }
        }
        // A window with nothing in it is of what was there before.
        self.windows.retain(|moves, w| {
            wholes.get(moves).is_none_or(|whole| w[1] > whole[0] && w[0] < whole[1])
        });
        for plot in all() {
            let Some(&whole) = wholes.get(&plot.moves) else { continue };
            let Some(fig) = self.figs.get_mut(&plot.row) else { continue };
            let f = &mut fig.view.figure;
            if fig.fit != Some(whole) {
                let view = fig.fit.is_some().then(|| f.view());
                let _ = f.set_number("fitXLow", whole[0]);
                let _ = f.set_number("fitXHigh", whole[1]);
                match view {
                    Some([x0, x1, y0, y1]) => _ = f.set_view(x0, x1, y0, y1),
                    None => _ = f.reset_view(),
                }
                fig.fit = Some(whole);
            }
            let shown = self.windows.get(&plot.moves).copied().unwrap_or(whole);
            let v = f.view();
            if !same_window([v[0], v[1]], shown) {
                let pointed = self.last.pointed == Some(plot.row);
                // A heat map is looked at whole, or where it was zoomed to: there is nothing in it
                // to fit its y to.
                let keep = pointed
                    || !app.settings.auto_fit_other
                    || plot.members.iter().any(|&key| app.is_grid(key));
                show_x(f, shown, keep);
            }
        }
    }

    /// Where the plots of a page are, each in the room it has: its header, its figures and what is
    /// said under them. Those one below the other have their panes in line.
    fn places(
        &mut self,
        app: &App,
        plots: &[(Item, Vec<Plot>)],
        rects: &[(ItemId, Rect)],
    ) -> Vec<ItemRects> {
        self.last.captions.clear();
        let mut out = Vec::with_capacity(plots.len());
        for ((item, plots), (_, rect)) in plots.iter().zip(rects) {
            let edge = if item.is_group() { GROUP_EDGE } else { 0.0 };
            let inner = rect.shrink2(Vec2::new(0.0, edge));
            let header = inner.with_max_y(inner.top() + HEADER_H);
            let captions: Vec<bool> =
                plots.iter().map(|p| !made_by(app, &p.members).is_empty()).collect();
            let said = captions.iter().filter(|c| **c).count() as f32 * CAPTION_H;
            let gaps = ROW_GAP * plots.len().saturating_sub(1) as f32;
            let free = (inner.height() - HEADER_H - said - gaps).max(0.0);
            let tall = free / plots.len().max(1) as f32;
            let mut y = header.bottom();
            let mut rows = Vec::with_capacity(plots.len());
            for (plot, caption) in plots.iter().zip(captions) {
                let column = Rect::from_x_y_ranges(inner.x_range(), y..=y + tall);
                y += tall;
                if caption {
                    let line = Rect::from_x_y_ranges(inner.x_range(), y..=y + CAPTION_H);
                    self.last.captions.push((plot.row, String::new(), line));
                    y += CAPTION_H;
                }
                y += ROW_GAP;
                rows.push(RowRects { id: plot.row, column, figure: column, pane: None });
            }
            out.push(ItemRects::new(item.id, *rect, header, Rect::NOTHING, rows));
        }
        let mut rows: Vec<&mut RowRects> = out.iter_mut().flat_map(|it| &mut it.rows).collect();
        let (columns, ids): (Vec<Rect>, Vec<RowId>) = rows.iter().map(|r| (r.column, r.id)).unzip();
        let own = |i: usize| self.figs.get(&ids[i]).and_then(|f| f.gutters).unwrap_or(GUTTERS);
        for (row, figure) in rows.iter_mut().zip(in_line(&columns, own)) {
            row.figure = figure;
        }
        out
    }

    /// The headers and the figures, and what the pointer does in them.
    #[allow(clippy::too_many_lines)]
    fn show_items(
        &mut self,
        ui: &mut Ui,
        app: &App,
        plots: &[(Item, Vec<Plot>)],
        items: &mut [ItemRects],
        offsets: &HashMap<FileId, f64>,
        acts: &mut Vec<Action>,
    ) {
        let ink = Ink::of(ui);
        let pointer = ui.input(|i| i.pointer.hover_pos());
        // What is held means to plotcore what Controls says it does.
        let controls = app.settings.controls;
        let x_key = controls::x_held(ui.ctx());
        let was_pressed = self.pressed.view.is_some();
        let (mut events, mut keys) =
            ui.input(|i| controls.translate(&i.events, i.modifiers, x_key, &mut self.pressed));
        let dragging = was_pressed || self.pressed.view.is_some();
        self.dragged_from = self.dragged_from.filter(|_| was_pressed);
        let upright = dragging && ui.input(|i| controls.axes(i.modifiers)) == Axes::Y;
        let double = double_click(ui);
        let mut moved: Option<Moved> = None;
        let mut regauged = false;
        self.last.pointed = None;
        for ((item, plots), it) in plots.iter().zip(items) {
            if item.is_group() {
                ui.painter().rect_filled(it.rect, CornerRadius::ZERO, ink.group);
            }
            let mut held = Held { drag: &mut self.drag, menu: &mut self.last.menu };
            plot_header::header(&mut held, ui, app, item, it, acts);
            for (plot, row) in plots.iter().zip(&mut it.rows) {
                let Some(fig) = self.figs.get_mut(&row.id) else { continue };
                // The pointer, where it is on this figure and on nothing over it.
                let on = ui.input(|i| i.pointer.latest_pos()).filter(|&p| {
                    row.figure.contains(p)
                        && ui.is_enabled()
                        && ui.ctx().layer_id_at(p).is_none_or(|l| l == ui.layer_id())
                });
                if pointer.is_some_and(|p| row.figure.contains(p)) {
                    self.last.pointed = Some(row.id);
                }
                let v = fig.view.figure.view();
                if dragging && on.is_some() && self.dragged_from.is_none() {
                    self.dragged_from = Some((row.id, [v[0], v[1]]));
                }
                let from = self.dragged_from.filter(|(of, _)| upright && *of == row.id);
                // A double click that fits one axis is not the one plotcore has, which fits both.
                let ours = double.filter(|&m| controls.axes(m) != Axes::Both && on.is_some());
                if ours.is_some() {
                    let _ = fig.view.figure.set_bool("viewGestures", false);
                }
                let id = ("analysis figure", row.id.item, row.id.member);
                let mut child = ui.new_child(UiBuilder::new().max_rect(row.figure).id_salt(id));
                let mut translate = || {
                    ui.ctx().input_mut(|i| {
                        std::mem::swap(&mut i.events, &mut events);
                        std::mem::swap(&mut i.modifiers, &mut keys);
                    });
                };
                translate();
                let response = fig.view.show(&mut child);
                translate();
                if let Some((_, [a, b])) = from.filter(|_| fig.view.changed()) {
                    let v = fig.view.figure.view();
                    let _ = fig.view.figure.set_view(a, b, v[2], v[3]);
                }
                if ours.is_some() {
                    let _ = fig.view.figure.set_bool("viewGestures", true);
                }
                let reset = double
                    .filter(|_| response.double_clicked_by(egui::PointerButton::Primary))
                    .map(|m| controls.axes(m));
                match reset {
                    Some(Axes::Both) => free_axes(fig),
                    Some(axes) => fit_shown(app, fig, axes, offsets),
                    None => {}
                }
                if fig.view.changed() || reset.is_some() {
                    ui.ctx().request_repaint();
                    let now = fig.view.figure.view();
                    let now = [now[0], now[1]];
                    if !same_window(now, [v[0], v[1]]) {
                        let (moves, from) = (plot.moves.clone(), [v[0], v[1]]);
                        moved = Some(Moved { moves, from, to: now, log: plot.over.1 });
                    }
                }
                plot_menu(&response, app, &plot.members, None, acts, &mut self.last.menu);
                // What the pointer is on of the highlights, unless it is at something else.
                let marked = on.filter(|_| !response.dragged()).and_then(|p| {
                    let local = p - row.figure.min;
                    highlights::at(&mut fig.view.figure, &fig.refs, local)
                });
                if let Some((which, _)) = marked.filter(|_| !response.context_menu_opened()) {
                    highlights::say(ui, app, which);
                    self.last.highlight = Some(which);
                }
                if response.clicked() {
                    let local = response.interact_pointer_pos().map(|p| p - row.figure.min);
                    let key = match (marked, &plot.members[..]) {
                        (Some(((of, _), true)), _) => app.result(of).map(|d| d.key()),
                        // A heat map is wherever its plot is.
                        (_, &[key]) if app.is_grid(key) => Some(key),
                        _ => local.and_then(|local| series_at(fig, local)),
                    };
                    if let Some(key) = key {
                        acts.push(Action::Select(Selection::Series(key)));
                    }
                }
                if let Some(scene) = fig.view.last_scene() {
                    let a = &scene.area;
                    let now = [a.x as f32, (scene.width - a.x - a.width) as f32];
                    let other = |old: [f32; 2]| {
                        (old[0] - now[0]).abs() > 0.25 || (old[1] - now[1]).abs() > 0.25
                    };
                    if fig.gutters.is_none_or(other) {
                        fig.gutters = Some(now);
                        regauged = true;
                    }
                    row.pane = Some(Rect::from_min_size(
                        row.figure.min + Vec2::new(a.x as f32, a.y as f32),
                        Vec2::new(a.width as f32, a.height as f32),
                    ));
                }
                match row.pane {
                    Some(pane) => paint_marks(ui, app, fig, row.figure.min, pane, offsets),
                    None => fig.marked.clear(),
                }
                overlay(ui, app, &plot.members, row);
                let region = fig.view.last_scene().and_then(|scene| scene.band);
                if let Some((region, band)) = region.zip(self.pressed.band) {
                    let corner = Vec2::new(region.x as f32, region.y as f32);
                    let size = Vec2::new(region.width as f32, region.height as f32);
                    let region = Rect::from_min_size(row.figure.min + corner, size);
                    let marks = controls.band_marks(ui.input(|i| i.modifiers), band, region);
                    paint_band_marks(ui, row.pane.unwrap_or(row.figure), &marks);
                }
                self.caption(ui, app, plot, row, acts);
            }
        }
        if regauged {
            ui.ctx().request_repaint();
        }
        if let Some(Moved { moves, from, to, log }) = moved {
            let whole = self.whole(&moves, plots);
            let to = if log { to } else { settled(to, Some(from), whole) };
            let all = whole.is_some_and(|[a, b]| {
                let air = (b - a) * 1e-9;
                to[0] <= a + air && to[1] >= b - air
            });
            match all {
                true => _ = self.windows.remove(&moves),
                false => _ = self.windows.insert(moves, to),
            }
            ui.ctx().request_repaint();
        }
    }

    /// All of x that those which move together are over.
    fn whole(&self, moves: &Moves, plots: &[(Item, Vec<Plot>)]) -> Option<[f64; 2]> {
        let theirs = plots.iter().flat_map(|(_, plots)| plots).filter(|p| p.moves == *moves);
        theirs.filter_map(|p| self.figs.get(&p.row)?.fit).next()
    }

    /// What made what is in a figure, under it: in line with its pane, and cut to its width. A click
    /// selects the result.
    fn caption(&mut self, ui: &Ui, app: &App, plot: &Plot, row: &RowRects, acts: &mut Vec<Action>) {
        let captions = &mut self.last.captions;
        let Some((_, says, rect)) = captions.iter_mut().find(|(of, ..)| *of == row.id) else {
            return;
        };
        let (t, font) = (carbon::of(ui), carbon::sans(carbon::LABEL));
        let left = row.pane.map_or(row.figure.left() + GUTTERS[0], |pane| pane.left());
        *rect = rect.with_min_x(left.min(rect.right()));
        let all = made_by(app, &plot.members);
        let mut job = LayoutJob::default();
        for (i, (text, kind, _)) in all.iter().enumerate() {
            let format = |ink| egui::TextFormat::simple(font.clone(), ink);
            if i > 0 {
                job.append("  ·  ", 0.0, format(t.text_secondary));
            }
            job.append(text, 0.0, format(kind.colour(t)));
        }
        *says = job.text.clone();
        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let (cut, size) = (galley.elided, galley.size());
        let at = Pos2::new(rect.left(), rect.center().y - size.y / 2.0);
        ui.painter().galley(at, galley, Color32::PLACEHOLDER);
        let there = rect.with_max_x(rect.left() + size.x);
        let id = Id::unique(("caption", row.id.item, row.id.member));
        let response = ui.interact(there, id, Sense::click());
        if let (true, Some((.., key))) = (response.clicked(), all.first()) {
            acts.push(Action::Select(Selection::Series(*key)));
        }
        let what = if cut { format!("{says}\n") } else { String::new() };
        response.hint(format!("{what}Click to select it and set its settings at the right"));
    }

    // --- cursors ---------------------------------------------------------------------------------

    /// What the plots say of what is under the pointer: of a line the sample, of a histogram the
    /// bin and of a heat map the cell; with Multi Cursor those over the same x say what they are at
    /// there.
    fn cursors(
        &mut self,
        ui: &Ui,
        app: &App,
        plots: &[(Item, Vec<Plot>)],
        items: &[ItemRects],
        offsets: &HashMap<FileId, f64>,
    ) -> Vec<Said> {
        let free =
            |p: Pos2| ui.is_enabled() && ui.ctx().layer_id_at(p).is_none_or(|l| l == ui.layer_id());
        let pointer = ui.input(|i| i.pointer.latest_pos().filter(|_| !i.pointer.any_down()));
        let Some(pointer) = pointer.filter(|p| free(*p) && self.drag.is_none()) else {
            return Vec::new();
        };
        let all: Vec<(&Plot, &RowRects, Rect)> = plots
            .iter()
            .zip(items)
            .flat_map(|((_, plots), it)| plots.iter().zip(&it.rows))
            .filter_map(|(plot, row)| Some((plot, row, row.pane?)))
            .collect();
        let Some(&(plot, row, pane)) = all.iter().find(|(.., pane)| pane.contains(pointer)) else {
            return Vec::new();
        };
        let mut said = Vec::new();
        let multi = app.settings.multi_cursor;
        let Some(fig) = self.figs.get_mut(&row.id) else { return said };
        let Some(first) = under(app, fig, plot, row, pointer, offsets) else { return said };
        let (key, x, _) = first;
        let mut told = vec![first];
        let lines = fig.lines.clone();
        let from = lines.iter().find(|(of, _)| *of == key).map(|(_, line)| *line);
        if let Some(from) = from.filter(|_| multi) {
            for &(of, line) in lines.iter().filter(|(of, _)| *of != key) {
                // On axes of their own the others are asked where the pointer is on theirs.
                let there = x_between(&mut fig.view.figure, from, line, x);
                told.extend(
                    there.and_then(|x| at_x(app, fig, of, line, x, row.figure.min, offsets)),
                );
            }
        }
        // In the order they are in the plot.
        let order = |key: SeriesKey| plot.members.iter().position(|k| *k == key);
        told.sort_by_key(|(of, ..)| order(*of));
        let cross = told.iter().position(|(of, ..)| *of == key).unwrap_or(0);
        if by_time(app, &plot.members) {
            hairs(ui, fig, pane, told[cross].2.at);
        }
        let written = |key, x| x_text(app, fig, key, x);
        said.extend(say(ui, &written, row, pane, &[(told, cross)], Some(pointer), &[]));
        let over = plot.over(app, key);
        for &(other, row, pane) in all.iter().filter(|_| multi) {
            if other.row == plot.row {
                continue;
            }
            let Some(fig) = self.figs.get_mut(&row.id) else { continue };
            let lines = fig.lines.clone();
            let told: Vec<Told> = lines
                .into_iter()
                .filter(|(k, _)| other.over(app, *k) == over)
                .filter_map(|(k, line)| at_x(app, fig, k, line, x, row.figure.min, offsets))
                .collect();
            let chosen = match app.selection {
                Selection::Series(key) => Some(key),
                _ => None,
            };
            let Some(cross) = crossed(&told, x, 0.0, chosen) else { continue };
            hairs(ui, fig, pane, told[cross].2.at);
            let written = |key, x| x_text(app, fig, key, x);
            let taken = boxes_in(&said, row.id);
            said.extend(say(ui, &written, row, pane, &[(told, cross)], None, &taken));
        }
        said
    }

    // --- dividing and dropping -------------------------------------------------------------------

    /// What is between two plots or more: dragged, it gives those on one side of it room from
    /// those on the other.
    fn dividers(&mut self, ui: &Ui, dividers: &[Divider], area: Rect) {
        let t = carbon::of(ui);
        for divider in dividers {
            let id =
                Id::unique(("page divider", self.pages.active().id, &divider.way, divider.after));
            let response = ui.interact(divider.rect, id, Sense::drag());
            let hot = response.hovered() || response.dragged();
            let line = match hot {
                true => Stroke::new(2.0, t.interactive),
                false => Stroke::new(1.0, t.border_subtle_00),
            };
            let (r, c) = (divider.rect, divider.rect.center());
            match divider.down {
                true => _ = ui.painter().hline(r.x_range(), c.y, line),
                false => _ = ui.painter().vline(c.x, r.y_range(), line),
            }
            // By where the pointer is and not by how far it went, or it would run ahead of the
            // line while that is held back by what is too small.
            if let Some(p) = response.interact_pointer_pos().filter(|_| response.dragged()) {
                let by = if divider.down { p.y - c.y } else { p.x - c.x };
                self.pages.active_mut().move_divider(divider, by, area);
                ui.ctx().request_repaint();
            }
            let cursor = match divider.down {
                true => CursorIcon::ResizeVertical,
                false => CursorIcon::ResizeHorizontal,
            };
            response.on_hover_cursor(cursor).hint("Drag to give the plots on one side more room");
        }
    }

    /// Where something is dropped at `p`: on the name of a tab, or somewhere on the page.
    fn aim_at(&self, p: Pos2, what: Dragged) -> Option<Aim> {
        let room = self.last.area;
        let page = self.pages.active();
        let on_tab = self.last.bar.tabs.iter().find(|(_, rect, _)| rect.contains(p));
        let (id, place) = if let Some((id, ..)) = on_tab {
            (*id, Place::Anywhere)
        } else if !room.contains(p) {
            return None;
        } else if self.last.items.is_empty() {
            (page.id, Place::Anywhere)
        } else {
            let far = |side: Side| match side {
                Side::Left => p.x - room.left(),
                Side::Right => room.right() - p.x,
                Side::Top => p.y - room.top(),
                Side::Bottom => room.bottom() - p.y,
            };
            let edge = Side::ALL.into_iter().filter(|side| far(*side) < EDGE);
            let edge = edge.min_by(|a, b| far(*a).total_cmp(&far(*b)));
            let several = self.last.items.len() > 1;
            let place = match (edge.filter(|_| several), self.last.items.iter()) {
                (Some(side), _) => Place::Edge(side),
                (None, mut items) => {
                    let it = items.find(|it| it.rect.contains(p))?;
                    let part = (p - it.rect.min) / it.rect.size();
                    let near = [
                        (part.x, Side::Left),
                        (1.0 - part.x, Side::Right),
                        (part.y, Side::Top),
                        (1.0 - part.y, Side::Bottom),
                    ];
                    let near = near.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
                    match near.filter(|(part, _)| *part < QUARTER) {
                        Some((_, side)) => Place::Beside(it.id, side),
                        None => Place::Join(it.id),
                    }
                }
            };
            (page.id, place)
        };
        let refused = self.pages.dropped(what, id, place, room.size()).err();
        Some(Aim { page: id, place, refused })
    }

    fn drag_and_drop(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        let Some(drag) = self.drag.clone() else { return };
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            (self.drag, self.aim, self.over_tab) = (None, None, None);
            return;
        }
        let pointer = ui.input(|i| i.pointer.latest_pos());
        self.aim = pointer.and_then(|p| self.aim_at(p, drag.what));
        // Held over a tab, that opens: what is dragged can then be put where it is to be.
        let on_tab = pointer.and_then(|p| {
            let tab = self.last.bar.tabs.iter().find(|(_, rect, _)| rect.contains(p))?;
            Some(tab.0).filter(|id| *id != self.pages.active().id)
        });
        let now = ui.input(|i| i.time);
        self.over_tab = match (on_tab, self.over_tab) {
            (Some(id), Some((was, since))) if id == was => Some((was, since)),
            (Some(id), _) => Some((id, now)),
            (None, _) => None,
        };
        if let Some((id, since)) = self.over_tab {
            if now - since >= HOLD {
                acts.push(Action::Page(Act::Open(id)));
                self.over_tab = None;
            } else {
                let left = std::time::Duration::from_secs_f64(HOLD - (now - since));
                ui.ctx().request_repaint_after(left);
            }
        }
        let can = self.aim.as_ref().is_some_and(|aim| aim.refused.is_none());
        ui.ctx().set_cursor_icon(if can { CursorIcon::Grabbing } else { CursorIcon::NoDrop });
        let painter =
            ui.ctx().layer_painter(LayerId::new(Order::Foreground, Id::unique("page drag")));
        let t = carbon::of(ui);
        if let Some(aim) = &self.aim {
            let area = self.last.area;
            let of = |id: ItemId| self.last.items.iter().find(|it| it.id == id).map(|it| it.rect);
            let tab = || self.last.bar.tabs.iter().find(|(id, ..)| *id == aim.page).map(|t| t.1);
            let (rect, says) = match aim.place {
                Place::Beside(id, side) => (of(id).map(|rect| side.of(rect, 0.5)), "Split"),
                Place::Edge(side) => (Some(side.of(area, 0.25)), "Beside all plots"),
                Place::Join(id) => (of(id), "Group with this plot"),
                Place::Anywhere
                    if self.last.items.is_empty() && aim.page == self.pages.active().id =>
                {
                    (Some(area), "Plot it here")
                }
                Place::Anywhere => (tab(), ""),
            };
            let same = aim.refused == Some(Refused::Same);
            if let Some(rect) = rect.filter(|_| !same) {
                let says = aim.refused.map_or(says, Refused::says);
                if aim.refused.is_none() {
                    paint_target(&painter, t, rect);
                }
                let font = carbon::semibold(carbon::BODY);
                let galley = painter.layout(
                    says.to_owned(),
                    font,
                    t.text_primary,
                    (rect.width() - 16.0).max(80.0),
                );
                // On a ground of its own, as it is over a plot.
                let size = galley.size() + Vec2::new(16.0, 8.0);
                let top =
                    Rect::from_min_size(rect.center_top(), Vec2::ZERO).translate(match aim.place {
                        Place::Anywhere if rect != area => Vec2::new(0.0, rect.height() + 4.0),
                        _ => Vec2::new(0.0, 8.0),
                    });
                let ground = Align2::CENTER_TOP.anchor_size(top.min, size);
                if !says.is_empty() {
                    painter.rect_filled(ground, CornerRadius::ZERO, t.layer_01);
                    painter.galley(ground.min + Vec2::new(8.0, 4.0), galley, t.text_primary);
                }
            }
        }
        if let Some(p) = pointer {
            paint_dragged(ui, &painter, &drag, p);
        }
        if ui.input(|i| i.pointer.any_released()) {
            if let Some(aim) = self.aim.take() {
                if aim.refused != Some(Refused::Same) {
                    acts.push(Action::Page(Act::Put(drag.what, aim.page, aim.place)));
                }
            }
            (self.drag, self.over_tab) = (None, None);
        }
    }
}

/// Whether the cursor of a plot is on the sample nearest in x to the pointer, as Controls can have
/// it, and not on that which is the nearest of all: that is only told of lines that do not turn
/// back.
fn by_time(app: &App, members: &[SeriesKey]) -> bool {
    app.settings.controls.snap == Snap::Time
        && members.iter().all(|&key| {
            app.is_line(key) && app.samples_of(key).is_none_or(|samples| samples.in_order())
        })
}

/// What was held as a double click ended, if one did.
fn double_click(ui: &Ui) -> Option<egui::Modifiers> {
    ui.input(|i| {
        let released = i.events.iter().rev().find_map(|e| match e {
            egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
                ..
            } => Some(*modifiers),
            _ => None,
        });
        released.filter(|_| i.pointer.button_double_clicked(egui::PointerButton::Primary))
    })
}

/// What a value of a series is said as.
fn value_line(app: &App, key: SeriesKey, y: f64) -> Line {
    let unit = match app.settings.units_in_readout {
        true => app.value_axis(key).unit,
        false => String::new(),
    };
    line_of(app.colour_at(key, y), y, &unit)
}

/// A number along an axis, with its unit if those are said.
fn along_text(app: &App, x: f64, unit: &str) -> String {
    let unit = if app.settings.units_in_readout { unit } else { "" };
    format!("{} {unit}", text::reading(x)).trim_end().to_owned()
}

/// Where a cursor is along x, as it is said there: of a histogram the bin.
fn x_text(app: &App, fig: &Fig, key: SeriesKey, x: f64) -> String {
    let along = app.x_axis(key);
    if let Some(axes) = &fig.axes {
        if axes.clock {
            return time_in(fig, x, app.settings.only_seconds);
        }
        if axes.own(key).is_some_and(|own| own.clock) {
            return text::time(x, app.settings.only_seconds);
        }
    }
    match bin_at(app, key, x) {
        Some((_, [a, b])) => {
            format!("{} – {}", text::reading(a), along_text(app, b, &along.unit))
        }
        None => along_text(app, x, &along.unit),
    }
}

/// The bin of a histogram that a place along its x is in, by its number, and its edges.
fn bin_at(app: &App, key: SeriesKey, x: f64) -> Option<(usize, [f64; 2])> {
    let over = app.over(key)?;
    let Shape::Bins { edges } = &over.analysis.shape else { return None };
    let shift = app.transform(key).shift;
    let own = (x - shift) / over.x;
    let after = edges.partition_point(|&edge| edge <= own);
    // The last has its own end in it.
    let i =
        if edges.last() == Some(&own) { after.saturating_sub(2) } else { after.checked_sub(1)? };
    let ends = [*edges.get(i)?, *edges.get(i + 1)?];
    Some((i, ends.map(|edge| edge * over.x + shift)))
}

/// What a plot says of what is under the pointer.
fn under(
    app: &App,
    fig: &mut Fig,
    plot: &Plot,
    row: &RowRects,
    pointer: Pos2,
    offsets: &HashMap<FileId, f64>,
) -> Option<Told> {
    let corner = row.figure.min;
    if by_time(app, &plot.members) {
        let taken = in_time(app, fig, row, pointer, offsets)?;
        let (key, _) = *fig.lines.iter().find(|(_, line)| *line == taken.line)?;
        let line = value_line(app, key, taken.y);
        return Some((key, taken.x, Note { at: corner + taken.at, line }));
    }
    let reading = fig.view.last_scene()?.reading.clone()?;
    let (key, line) = *fig.lines.iter().find(|(_, line)| *line == reading.line)?;
    let at = corner + Vec2::new(reading.px as f32, reading.py as f32);
    if app.is_grid(key) {
        // The value there, and of what.
        let mut says = value_line(app, key, reading.value);
        let y = along_text(app, reading.y, &app.y_axis(key).unit);
        says.text = format!("{y}: {}", says.text);
        return Some((key, reading.x, Note { at, line: says }));
    }
    if !app.is_line(key) {
        return at_x(app, fig, key, line, reading.x, corner, offsets);
    }
    Some((key, reading.x, Note { at, line: value_line(app, key, reading.y) }))
}

/// What a series of a figure says at a place along x: the sample nearest to it, or the bin it is
/// in. A heat map has many values there and says none.
fn at_x(
    app: &App,
    fig: &mut Fig,
    key: SeriesKey,
    line: i32,
    x: f64,
    corner: Pos2,
    offsets: &HashMap<FileId, f64>,
) -> Option<Told> {
    if let Some((i, [a, b])) = bin_at(app, key, x) {
        let y = app.shows(key).value(app.samples_of(key)?.y_at(i));
        let middle = a + (b - a) / 2.0;
        let at = fig.view.figure.pixel_at(middle, y, Some(line))?;
        let at = corner + Vec2::new(at[0] as f32, at[1] as f32);
        return Some((key, middle, Note { at, line: value_line(app, key, y) }));
    }
    let samples = Samples::plotted(app, key, offsets)?;
    let says = |key, y| value_line(app, key, y);
    told_at(&mut fig.view.figure, [(key, line, samples)], x, None, corner, &says).pop()
}

pub fn show(ui: &mut Ui, app: &mut App) {
    let mut acts = Vec::new();
    let mut state = std::mem::take(&mut app.analysis);
    state.frame(ui, app, &mut acts);
    app.analysis = state;
    // The other tabs have nothing on the screen.
    app.map.pointed.clear();
    app.map.last = crate::geo::map::Geometry::default();
    app.geo.last.map = None;
    for act in acts {
        app.act(act);
    }
}
