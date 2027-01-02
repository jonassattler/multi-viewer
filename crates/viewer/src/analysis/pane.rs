//! A page of the Analysis tab as it is drawn, and what is done to it with the mouse.
//!
//! Every plot of a page is one or more figures, each a [`crate::figure`] as those over time are,
//! with its own window along x. Those over the same -- the same unit on the same scale -- are moved
//! and zoomed together while the page has them linked, and so are the plots of a group with one x
//! axis; those with an x axis each in one window are moved by themselves, all of them at once. A
//! heat map always has a figure to itself. Under each is what made it, in the colour of the category
//! of its script.
//! What is dragged on it is in [`carry`].

use std::collections::{HashMap, HashSet};

use egui::{CornerRadius, Pos2, Rect, Sense, Ui, UiBuilder, Vec2};
use plotcore::Figure;
use plotcore_egui::Strokes;

use super::axes::{named, Along};
use super::carry::{self, Hand, Room};
use super::layout::{Divider, Page, PageId, Pages, LEAST};
use super::tabs::{self, Bar};
use crate::app::{Action, App, Selection, SeriesData};
use crate::carbon;
use crate::controls::{self, Axes, Snap};
use crate::cursor::{Line, Note};
use crate::export::picture::{Across, LineLook, Plot as Pictured, Row as PicturedRow, Subject};
use crate::figure::{
    amend, amendable, boxes_in, build_cost, crossed, feet_of, fit_shown, free_axes, hairs, in_time,
    line_of, make, new_fig, overlay, paint_band_marks, paint_marks, reset_along, same_window, say,
    say_why, series_at, show_x, shown_told, time_in, told_at, view_of, x_between, Dress, Fig,
    LineRecipe, Look, Makers, Named, OwnX, Paint, RowId, RowRects, Said, Samples, Told,
    BUILD_BUDGET_NS, FEET, GUTTERS, INLINE_NS,
};
use crate::files::{FileId, SeriesKey};
use crate::highlights;
use crate::i18n;
use crate::layout::{Dragged, GroupMode, Item, ItemId};
use crate::names::Name;
use crate::pane::{
    at_one_height, in_line, settled, shares, Ink, BAR_GAP, BAR_H, GROUP_EDGE, HEADER_H, MARGIN,
    ROW_GAP,
};
use crate::plot_header::{self, plot_menu, Held, ItemRects};
use crate::post::Shape;
use crate::text;
use crate::tr;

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

/// What figures side by side have in common along y: the group they are in, and the same of y.
type Level = (ItemId, Scale);

/// One figure of a page: the series in it, and on what axes they are.
struct Plot {
    row: RowId,
    members: Vec<SeriesKey>,
    shared: Option<GroupMode>,
    moves: Moves,
    /// What its x axis is of; with one for each line, what that of the first is of.
    over: Scale,
    /// What it has in common with others beside it.
    level: Option<Level>,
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

/// Where everything was drawn last frame.
#[derive(Clone, Debug)]
pub struct Geometry {
    /// The page, without the bar over it.
    pub area: Rect,
    pub bar: tabs::Rects,
    pub items: Vec<ItemRects>,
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
    /// The room for the numbers under the plots.
    foot: crate::figure::Room,
    /// The part of x that is shown, where that is not all of it.
    windows: HashMap<Moves, [f64; 2]>,
    /// The same of the y of those side by side; and all there is of it.
    levels: HashMap<Level, [f64; 2]>,
    whole_levels: HashMap<Level, [f64; 2]>,
    /// What is dragged, if something is.
    pub hand: Hand,
    pub last: Geometry,
    /// Where a button went down for a drag that plotcore is to have.
    pressed: controls::Pressed,
    /// A drag that began on a y axis, and where the button went down.
    y_gesture: crate::figure::YGesture,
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
    let apart = |key: &SeriesKey| !item.arrangement.in_one() || app.is_grid(*key);
    let (apart, together): (Vec<_>, Vec<_>) = item.members.iter().copied().partition(apart);
    if !item.arrangement.in_one() && !item.bands.is_empty() {
        let mut rows = Vec::new();
        for band in item.bands_of() {
            if let Some(&first) = band.first() {
                rows.push((row(Some(first)), band));
            }
        }
        let taken: Vec<SeriesKey> =
            rows.iter().flat_map(|(_, band)| band.iter().copied()).collect();
        return rows
            .into_iter()
            .chain(
                apart
                    .into_iter()
                    .filter(|k| app.is_grid(*k) && !taken.contains(k))
                    .map(|key| (row(Some(key)), vec![key])),
            )
            .collect();
    }
    let first = (!together.is_empty()).then(|| (row(None), together));
    first.into_iter().chain(apart.into_iter().map(|key| (row(Some(key)), vec![key]))).collect()
}

/// The air plotcore leaves at each end of an axis that is fitted, as a share of what is on it.
const AIR: f64 = 0.05;

/// A range of an axis with so much of it more at each end, on the scale of the axis.
fn widened([a, b]: [f64; 2], log: bool, by: f64) -> [f64; 2] {
    let (from, to) = if log { (a.ln(), b.ln()) } else { (a, b) };
    let more = (to - from) * by;
    let out = [from - more, to + more];
    if log {
        out.map(f64::exp)
    } else {
        out
    }
}

/// What an axis shows that is fitted to a range.
fn aired(range: [f64; 2], log: bool) -> [f64; 2] {
    widened(range, log, AIR)
}

/// The range an axis is fitted to that shows this.
fn bare(shown: [f64; 2], log: bool) -> [f64; 2] {
    widened(shown, log, -AIR / (1.0 + 2.0 * AIR))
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
    let of = item.arrangement;
    // What is said of an axis for all of them holds for each; and else what its own scripts say.
    let logs = app.logs_of(item);
    let first = item.members.first().map(|&key| app.x_axis(key)).unwrap_or_default();
    // A page has a window for what is over the same, and a group one for all that is in it: where
    // that is not over the same, too, if that is what was asked for.
    let same = item.members.iter().all(|&key| app.x_axis(key).goes_with(&first));
    let plot = |(row, members): (RowId, Vec<SeriesKey>)| {
        let along: Vec<_> = members.iter().map(|&key| app.x_axis(key)).collect();
        let own = app.logs(item, &members);
        let y = app.y_axis(members[0]);
        let beside = |key: &&SeriesKey| app.y_axis(**key).goes_with(&y);
        let leveled =
            item.is_group() && of.side_by_side() && item.members.iter().filter(beside).count() > 1;
        let log =
            [if of.common_x() { logs[0] } else { own[0] }, if leveled { logs[1] } else { own[1] }];
        let over = (along[0].quantity(), log[0]);
        // An x axis each, in one window: what that shows is a part of each of them.
        let each = of.in_one() && !of.common_x() && members.len() > 1;
        let alone = item.is_group() && !of.common_x();
        let moves = match (alone, page.linked && same) {
            (true, _) => Moves::Alone(row),
            (false, true) => Moves::Page(page.id, over.clone()),
            (false, false) => Moves::Group(item.id, (first.quantity(), log[0])),
        };
        // Written as a clock, a time says itself what it is in.
        let as_clock = |time: bool| time && !app.settings.only_seconds;
        let called = |clock: bool, x: String| if clock { tr!("info-time").to_owned() } else { x };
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
            false => common(along.iter().map(|x| (x.label.to_string(), x.unit.clone()))),
        };
        Plot {
            row,
            shared: (members.len() > 1).then_some(match (of.in_one(), of.common_y()) {
                (false, _) if item.band_own_axes(&members) => GroupMode::Shared,
                (false, _) => GroupMode::Same,
                (true, true) => GroupMode::Same,
                (true, false) => GroupMode::Shared,
            }),
            moves,
            over,
            level: leveled.then(|| (item.id, (y.quantity(), log[1]))),
            axes: Named { x: called(clock, x), log, clock, time, own },
            members,
        }
    };
    rows_of(app, item).into_iter().map(plot).collect()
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

    /// The figure of a row, for tests.
    pub fn figure(&self, row: RowId) -> Option<&Figure> {
        self.figs.get(&row).map(|f| &f.view.figure)
    }

    pub fn scene(&self, row: RowId) -> Option<&plotcore::Scene> {
        self.figs.get(&row).and_then(|f| f.view.last_scene())
    }

    fn drag_axis(&mut self, ui: &Ui, item: ItemId, row: &RowRects, events: &mut Vec<egui::Event>) {
        let Some(fig) = self.figs.get(&row.id) else { return };
        let held = self.hand.drag.is_some();
        if let Some(key) = crate::figure::drag_axis(ui, row.figure, fig, events, held) {
            self.hand.take(crate::plot_header::Drag {
                what: Dragged::Axis(item, key),
                label: Name::default(),
                colour: None,
            });
        }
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
        self.levels.retain(|(item, _), _| !items.contains(item));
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
                let beside = item.is_group() && item.arrangement.side_by_side();
                Pictured { item: item.id, rows, beside }
            })
            .collect();
        Subject {
            loading: plots.iter().flat_map(|p| &p.rows).any(|r| r.loading),
            plots,
            tables: Vec::new(),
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
        let y_axes = self.pages.item(row.item).map(|i| i.axes.clone()).unwrap_or_default();
        let axis_order =
            self.pages.item(row.item).map(|i| i.axis_order.clone()).unwrap_or_default();
        let recipe =
            crate::figure::recipe_ordered(app, &members, shared, offsets, &y_axes, &axis_order);
        let fig = self.figs.get(&row).filter(|f| !f.lines.is_empty());
        let marked = |key| fig.is_some_and(|f| f.marked.contains_key(&key));
        let look = |l: &LineRecipe| LineLook::of(app, l.key, &l.unit, marked(l.key));
        let view = fig.map(|f| f.view.figure.view());
        PicturedRow {
            id: row,
            built: crate::figure::signature_ordered(
                app,
                &members,
                shared,
                offsets,
                &y_axes,
                &axis_order,
            ),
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
        let held = self.hand.drag.is_some();
        let (pages, menu) = (&self.pages, &mut self.last.menu);
        self.last.bar = self.bar.show(ui, app, pages, bar, held, acts, menu, tabs::tools);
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
        self.show_levels(&plots);

        let (rects, dividers) = page.lay(area);
        let mut items = self.places(&plots, &rects);
        self.show_items(ui, app, &plots, &mut items, &offsets, acts);
        let cursors = self.cursors(ui, app, &plots, &items, &offsets);
        plot_header::copied(ui, &items, acts);
        carry::dividers(ui, &mut self.pages, &dividers, area);
        if items.is_empty() {
            let hint =
                if app.files.is_empty() { tr!("plots-empty-files") } else { tr!("analysis-empty") };
            carbon::say_in(ui, area, hint);
        }
        self.last = Geometry { items, dividers, cursors, ..std::mem::take(&mut self.last) };
        let (last, pages) = (&self.last, &self.pages);
        let items: Vec<(ItemId, Rect)> = last.items.iter().map(|it| (it.id, it.rect)).collect();
        let room = Room {
            pages,
            area,
            tabs: &last.bar.tabs,
            items: &items,
            drawn: &last.items,
            figs: Some(&self.figs),
        };
        self.hand.carry(ui, &room, |_, _| None, acts);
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
            let own = std::mem::take(&mut fig.own);
            fig.made_again();
            fig.own = own;
            if !fig.own.is_empty() {
                crate::figure::put_axes(fig);
            }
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
                decimal: i18n::current().decimal,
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
            let y_axes = self.pages.item(row.item).map(|i| i.axes.clone()).unwrap_or_default();
            let axis_order =
                self.pages.item(row.item).map(|i| i.axis_order.clone()).unwrap_or_default();
            let sig = crate::figure::signature_ordered(
                app,
                members,
                *shared,
                offsets,
                &y_axes,
                &axis_order,
            );
            if fig.built.as_ref() != Some(&sig) {
                let running = self.makers.running.contains(row);
                let amended = amendable(app, fig, &sig).filter(|_| !running);
                if let Some((before, cost)) = amended {
                    if built_now > 0 && built_now + cost > BUILD_BUDGET_NS {
                        ui.ctx().request_repaint();
                        self.waiting += 1;
                    } else {
                        built_now += cost.max(1);
                        let recipe = crate::figure::recipe_ordered(
                            app,
                            members,
                            *shared,
                            offsets,
                            &y_axes,
                            &axis_order,
                        );
                        fig.lines = amend(&mut fig.view.figure, &recipe, &fig.lines, &before, &sig);
                        fig.built = Some(sig);
                        fig.colours.clear();
                        fig.groups = None;
                        if !fig.own.is_empty() {
                            crate::figure::put_axes(fig);
                        }
                    }
                } else {
                    let cost = build_cost(app, members);
                    if self.makers.running.contains(row) {
                        self.waiting += 1;
                    } else if cost > INLINE_NS {
                        let recipe = crate::figure::recipe_ordered(
                            app,
                            members,
                            *shared,
                            offsets,
                            &y_axes,
                            &axis_order,
                        );
                        let look = Look { paint, fit: None, x_view: None, size: None };
                        self.makers.start(ui.ctx(), *row, sig, look, move |f| make(f, &recipe));
                        self.waiting += 1;
                    } else if built_now > 0 && built_now + cost > BUILD_BUDGET_NS {
                        // Next frame: this one has made enough lines.
                        ui.ctx().request_repaint();
                        self.waiting += 1;
                    } else {
                        built_now += cost.max(1);
                        let recipe = crate::figure::recipe_ordered(
                            app,
                            members,
                            *shared,
                            offsets,
                            &y_axes,
                            &axis_order,
                        );
                        fig.lines = make(&mut fig.view.figure, &recipe);
                        fig.built = Some(sig);
                        let own = std::mem::take(&mut fig.own);
                        fig.made_again();
                        fig.own = own;
                        if !fig.own.is_empty() {
                            crate::figure::put_axes(fig);
                        }
                    }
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
                let _ = f.set_number("fitYLow", f64::NAN);
                let _ = f.set_number("fitYHigh", f64::NAN);
                // Only a view that is set has plotcore look at how far the lines go now.
                let _ = f.set_view(0.0, 1.0, 0.0, 1.0);
                let _ = f.reset_view();
                if fig.own.is_empty() {
                    crate::figure::fit_own_to_drawn(fig);
                } else {
                    crate::figure::put_axes(fig);
                }
                let f = &mut fig.view.figure;
                let [x0, x1, y0, y1] = f.view();
                let real = |w: &[f64; 2]| w[0].is_finite() && w[1] > w[0];
                fig.whole = Some([x0, x1]).filter(real);
                let log = f.get_bool("yLog").unwrap_or(false);
                fig.whole_y = Some([y0, y1]).filter(real).map(|w| bare(w, log));
                (fig.fit, fig.level) = (None, None);
            }
            crate::figure::apply_axis_order(fig, &item.axes, &item.axis_order, *shared);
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
                // to fit its y to. And the y of some side by side is not one's own.
                let keep = pointed
                    || plot.level.is_some()
                    || !app.settings.auto_fit_other
                    || plot.members.iter().any(|&key| app.is_grid(key));
                show_x(f, shown, keep);
            }
        }
    }

    /// Have figures side by side show the same of y: all that any of them is at, or what a hand made
    /// of that in one of them.
    fn show_levels(&mut self, plots: &[(Item, Vec<Plot>)]) {
        let all = || plots.iter().flat_map(|(_, plots)| plots);
        self.whole_levels.clear();
        for plot in all() {
            let own = self.figs.get(&plot.row).and_then(|fig| fig.whole_y);
            let Some((level, [a, b])) = plot.level.clone().zip(own) else { continue };
            let whole = self.whole_levels.entry(level).or_insert([a, b]);
            *whole = [whole[0].min(a), whole[1].max(b)];
        }
        for plot in all() {
            let Some(fig) = self.figs.get_mut(&plot.row) else { continue };
            let whole = plot.level.as_ref().and_then(|level| self.whole_levels.get(level)).copied();
            let f = &mut fig.view.figure;
            if fig.level != whole {
                // plotcore shows no more than there is: it is told what there is besides.
                let [low, high] = whole.unwrap_or([f64::NAN; 2]);
                let _ = f.set_number("fitYLow", low);
                let _ = f.set_number("fitYHigh", high);
                // Only a view that is set has plotcore look at that.
                let [x0, x1, y0, y1] = f.view();
                let _ = f.set_view(x0, x1, y0, y1);
                reset_along(f, Axes::Y);
                fig.level = whole;
            }
            let hand = plot.level.as_ref().and_then(|level| self.levels.get(level)).copied();
            let log = plot.axes.log[1];
            let Some(shown) = hand.or(whole.map(|w| aired(w, log))) else { continue };
            let v = f.view();
            if !same_window([v[2], v[3]], shown) {
                let _ = f.set_view(v[0], v[1], shown[0], shown[1]);
            }
        }
    }

    /// Where the plots of a page are, each in the room it has: its header, and its figures. Those one
    /// below the other have their panes in line, and so have those side by side in a group.
    fn places(&self, plots: &[(Item, Vec<Plot>)], rects: &[(ItemId, Rect)]) -> Vec<ItemRects> {
        let mut out = Vec::with_capacity(plots.len());
        for ((item, plots), (_, rect)) in plots.iter().zip(rects) {
            let edge = if item.is_group() { GROUP_EDGE } else { 0.0 };
            let inner = rect.shrink2(Vec2::new(0.0, edge));
            let header = inner.with_max_y(inner.top() + HEADER_H);
            let room = inner.with_min_y(header.bottom());
            let row = |(plot, column): (&Plot, Rect)| RowRects {
                id: plot.row,
                column,
                figure: column,
                pane: None,
            };
            let beside = item.is_group() && item.arrangement.side_by_side();
            let rows = plots.iter().zip(shares(room, plots.len(), ROW_GAP, beside));
            let rows = rows.map(row).collect();
            out.push(ItemRects::new(item.id, *rect, header, Rect::NOTHING, rows));
        }
        let mut rows: Vec<&mut RowRects> = out.iter_mut().flat_map(|it| &mut it.rows).collect();
        let (columns, ids): (Vec<Rect>, Vec<RowId>) = rows.iter().map(|r| (r.column, r.id)).unzip();
        let own = |i: usize| self.figs.get(&ids[i]).and_then(|f| f.gutters).unwrap_or(GUTTERS);
        for (row, figure) in rows.iter_mut().zip(in_line(&columns, own)) {
            row.figure = figure;
        }
        for ((item, _), it) in plots.iter().zip(&mut out) {
            if item.is_group() && item.arrangement.side_by_side() {
                let feet = |row: &RowRects| self.figs.get(&row.id).and_then(|f| f.feet);
                let feet: Vec<_> = it.rows.iter().map(|r| feet(r).unwrap_or(FEET)).collect();
                let figures: Vec<Rect> = it.rows.iter().map(|row| row.figure).collect();
                let level = at_one_height(&figures, |i| feet[i]);
                for (row, figure) in it.rows.iter_mut().zip(level) {
                    row.figure = figure;
                }
            }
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
        let mut raised: Option<(Level, Option<[f64; 2]>)> = None;
        let mut regauged = false;
        self.last.pointed = None;
        for ((item, plots), it) in plots.iter().zip(items) {
            if item.is_group() {
                ui.painter().rect_filled(it.rect, CornerRadius::ZERO, ink.group);
            }
            let mut held = Held { drag: &mut self.hand.drag, menu: &mut self.last.menu };
            plot_header::header(&mut held, ui, app, item, it, acts);
            for (plot, row) in plots.iter().zip(&mut it.rows) {
                if ui.input(|i| i.modifiers.alt) {
                    self.drag_axis(ui, item.id, row, &mut events);
                }
                let Some(fig) = self.figs.get_mut(&row.id) else { continue };
                if !ui.input(|i| i.modifiers.alt)
                    && crate::figure::y_axis_gesture(
                        ui,
                        row.id,
                        row.figure,
                        fig,
                        &mut events,
                        &mut self.y_gesture,
                    )
                {
                    ui.ctx().request_repaint();
                }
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
                if let Some(axes) = &fig.axes {
                    let feet = feet_of(&mut fig.view.figure, &fig.lines, axes);
                    self.foot.make(ui.ctx(), &mut fig.view.figure, &feet, axes.log[0]);
                }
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
                    let [x0, x1, y0, y1] = fig.view.figure.view();
                    if let Some(level) = &plot.level {
                        if reset == Some(Axes::Both) {
                            raised = Some((level.clone(), None));
                        } else if !same_window([y0, y1], [v[2], v[3]]) {
                            raised = Some((level.clone(), Some([y0, y1])));
                        }
                    }
                    let now = [x0, x1];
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
                        acts.push(Action::Pick(key));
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
                    let now = [a.y as f32, (scene.height - a.y - a.height) as f32];
                    if fig.feet.replace(now).is_none_or(|was| {
                        (was[0] - now[0]).abs() > 0.25 || (was[1] - now[1]).abs() > 0.25
                    }) {
                        regauged |= plot.level.is_some();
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
                if let Some(scene) = fig.view.last_scene() {
                    say_why(
                        ui.painter(),
                        scene,
                        row.figure.min.to_vec2(),
                        carbon::of(ui).text_primary,
                    );
                }
                let region = fig.view.last_scene().and_then(|scene| scene.band);
                if let Some((region, band)) = region.zip(self.pressed.band) {
                    let corner = Vec2::new(region.x as f32, region.y as f32);
                    let size = Vec2::new(region.width as f32, region.height as f32);
                    let region = Rect::from_min_size(row.figure.min + corner, size);
                    let marks = controls.band_marks(ui.input(|i| i.modifiers), band, region);
                    paint_band_marks(ui, row.pane.unwrap_or(row.figure), &marks);
                }
            }
        }
        if regauged {
            ui.ctx().request_repaint();
        }
        if let Some((level, to)) = raised {
            let whole = self.whole_levels.get(&level).map(|&w| aired(w, level.1 .1));
            let all = |[low, high]: &[f64; 2]| {
                whole.is_some_and(|[a, b]| {
                    let air = (b - a) * 1e-9;
                    *low <= a + air && *high >= b - air
                })
            };
            match to.filter(|to| !all(to)) {
                Some(to) => _ = self.levels.insert(level, to),
                None => _ = self.levels.remove(&level),
            }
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

    // --- cursors ---------------------------------------------------------------------------------

    /// What the plots say of what is under the pointer: of a line the sample, of a histogram the
    /// bin and of a heat map the cell; with Multi Cursor those over the same x say what they are at
    /// there, and heat maps over the same x and y what they are at the same place.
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
        let Some(pointer) = pointer.filter(|p| free(*p) && self.hand.drag.is_none()) else {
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
        // A heat map says of a place on it, and not of all that is at an x.
        let reading = fig.view.last_scene().and_then(|scene| scene.reading.as_ref());
        let y = reading.filter(|_| app.is_grid(key)).map(|r| (app.y_axis(key), r.y));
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
        if let Some(scene) = fig.view.last_scene() {
            told = shown_told(scene, row.figure.min, &lines, told);
        }
        let Some(cross) =
            told.iter().position(|(of, ..)| *of == key).or_else(|| (!told.is_empty()).then_some(0))
        else {
            return said;
        };
        if by_time(app, &plot.members) {
            hairs(ui, fig, pane, told[cross].2.at);
        }
        let written = |key, x| x_text(app, fig, key, x);
        said.extend(say(ui, &written, row, pane, &[(told, cross)], Some(pointer), &[]));
        // Whether one of them is logarithmic does not matter: an x is the same in both.
        let (over, _) = plot.over(app, key);
        for &(other, row, pane) in all.iter().filter(|_| multi) {
            if other.row == plot.row {
                continue;
            }
            let Some(fig) = self.figs.get_mut(&row.id) else { continue };
            let lines = fig.lines.clone();
            let told: Vec<Told> = lines
                .iter()
                .copied()
                .filter(|(k, _)| other.over(app, *k).0 == over)
                .filter_map(|(k, line)| match app.is_grid(k) {
                    true => {
                        let (_, y) = y.as_ref().filter(|(of, _)| app.y_axis(k).goes_with(of))?;
                        in_cell(app, fig, k, line, [x, *y], row.figure.min, offsets)
                    }
                    false => at_x(app, fig, k, line, x, row.figure.min, offsets),
                })
                .filter(|(.., note)| pane.expand(1.0).contains(note.at))
                .collect();
            let told = match fig.view.last_scene() {
                Some(scene) => shown_told(scene, row.figure.min, &lines, told),
                None => told,
            };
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
        let line = cell_line(app, key, reading.y, reading.value);
        return Some((key, reading.x, Note { at, line }));
    }
    if !app.is_line(key) {
        return at_x(app, fig, key, line, reading.x, corner, offsets);
    }
    Some((key, reading.x, Note { at, line: value_line(app, key, reading.y) }))
}

/// What a heat map says of a cell: the value there, and of what.
fn cell_line(app: &App, key: SeriesKey, y: f64, value: f64) -> Line {
    let mut says = value_line(app, key, value);
    says.text = format!("{}: {}", along_text(app, y, &app.y_axis(key).unit), says.text);
    says
}

/// Which of a heat map's cells along an axis a place is in, by what those are at: each goes half way
/// to the next, as the axis has it. None beside all of them.
fn cell_at(nodes: impl Iterator<Item = f64>, log: bool, at: f64) -> Option<usize> {
    let place = |v: f64| if log { v.log10() } else { v };
    let shown = |(_, v): &(usize, f64)| !log || *v > 0.0;
    let nodes: Vec<(usize, f64)> =
        nodes.enumerate().filter(shown).map(|(i, v)| (i, place(v))).collect();
    let at = place(at);
    // The nearest of them, and how far the cells at the two ends go: as far as to the next one.
    let last = nodes.len().checked_sub(1)?;
    let next = nodes.partition_point(|(_, v)| *v <= at);
    let off = |i: usize| (at - nodes[i].1).abs();
    let i = match next {
        0 => 0,
        n if n > last || off(n - 1) < off(n) => n - 1,
        n => n,
    };
    let step = |a: usize, b: usize| (nodes[b].1 - nodes[a].1) / 2.0;
    let reach = match (last, i) {
        (0, _) => 0.5,
        (_, 0) => step(0, 1),
        (_, i) => step(i - 1, i),
    };
    ((1..=last).contains(&next) || off(i) <= reach).then_some(nodes[i].0)
}

/// What a heat map of a figure says at a place on it: the cell that is in.
fn in_cell(
    app: &App,
    fig: &mut Fig,
    key: SeriesKey,
    line: i32,
    [x, y]: [f64; 2],
    corner: Pos2,
    offsets: &HashMap<FileId, f64>,
) -> Option<Told> {
    let over = app.over(key)?;
    let Shape::Grid { x: across, y: up, .. } = &over.analysis.shape else { return None };
    let [log_x, log_y] = fig.axes.as_ref().map_or([false; 2], |axes| axes.log);
    let shift = app.time_shift(key, offsets);
    let (own_x, own_y) = (|v: &f64| v * over.x + shift, |v: &f64| v * over.y);
    let i = cell_at(across.iter().map(own_x), log_x, x)?;
    let j = cell_at(up.iter().map(own_y), log_y, y)?;
    let value = app.shows(key).value(app.samples_of(key)?.y_at(j * across.len() + i));
    let (x, y) = (own_x(&across[i]), own_y(&up[j]));
    let at = fig.view.figure.pixel_at(x, y, Some(line))?;
    let at = corner + Vec2::new(at[0] as f32, at[1] as f32);
    Some((key, x, Note { at, line: cell_line(app, key, y, value) }))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_in_the_cell_it_is_the_nearest_to() {
        let at = |nodes: &[f64], log, at| cell_at(nodes.iter().copied(), log, at);
        let nodes = [0.0, 1.0, 3.0];
        let places = [-0.6, -0.4, 0.4, 0.6, 1.9, 2.1, 3.9, 4.1];
        let cells = places.map(|v| at(&nodes, false, v));
        assert_eq!(cells, [None, Some(0), Some(0), Some(1), Some(1), Some(2), Some(2), None]);
        // On a logarithmic axis half way is the geometric middle, and there is no zero.
        let nodes = [0.0, 1.0, 100.0];
        let cells = [0.2, 9.0, 11.0, 900.0, 1100.0].map(|v| at(&nodes, true, v));
        assert_eq!(cells, [Some(1), Some(1), Some(2), Some(2), None]);
        // One alone, and none.
        assert_eq!([2.4, 2.6].map(|v| at(&[2.0], false, v)), [Some(0), None]);
        assert_eq!(at(&[], false, 0.0), None);
    }
}
