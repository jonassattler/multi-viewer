//! What is dragged on the pages of the Analysis tab and of the KPIs tab: the lines between two things
//! on a page, and those things themselves.
//!
//! What is dragged is dropped beside a plot, on its edges, to split its room; on its middle, to be
//! one group with it; at the edge of the page, to be beside all there is; and on the name of a
//! tab, which opens if it is held there. It is the same with tables, whose rows are put together.

use egui::{
    Align2, CornerRadius, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense, Stroke, Ui, Vec2,
};

use super::layout::{Divider, Holds, PageId, Pages, Place, Refused, Side};
use super::Act;
use crate::app::Action;
use crate::carbon::{self, Hint};
use crate::layout::{Dragged, ItemId};
use crate::plot_header::{paint_dragged, paint_target, Drag};
use crate::tr;

/// How near to the edge of a page something is dropped to be beside all of it.
const EDGE: f32 = 16.0;
/// How far something is moved at the least for it to be put anywhere.
const MOVED: f32 = 6.0;
/// The part of a plot at each of its sides where something is dropped beside it.
const QUARTER: f32 = 0.25;
/// How long something is held over the name of a tab until that opens, in seconds.
const HOLD: f64 = 0.6;

/// Where what is dragged would go, and whether it can.
#[derive(Clone, Debug, PartialEq)]
pub struct Aim {
    pub page: PageId,
    pub place: Place,
    pub refused: Option<Refused>,
}

/// What is dragged, and where to.
#[derive(Default)]
pub struct Hand {
    pub drag: Option<Drag>,
    pub aim: Option<Aim>,
    /// Whether it was moved away from where it was taken.
    moved: bool,
    /// The tab something is held over, and since when.
    over_tab: Option<(PageId, f64)>,
}

/// What it is dragged over: the page that is open, and the tabs of all of them.
pub struct Room<'a> {
    pub pages: &'a Pages,
    pub area: Rect,
    pub tabs: &'a [(PageId, Rect, Rect)],
    /// What is on the page, and where.
    pub items: &'a [(ItemId, Rect)],
    /// The plots as drawn, for the plot area and the y axes; empty for tables.
    pub(crate) drawn: &'a [crate::plot_header::ItemRects],
    /// The figures of those plots, for the y axes of the last scene.
    pub(crate) figs:
        Option<&'a std::collections::HashMap<crate::figure::RowId, crate::figure::Fig>>,
}

/// What is between two things on a page or more: dragged, it gives those on one side of it room
/// from those on the other.
pub fn dividers(ui: &Ui, pages: &mut Pages, dividers: &[Divider], area: Rect) {
    let t = carbon::of(ui);
    let holds = pages.holds.key();
    for divider in dividers {
        let id =
            Id::unique(("page divider", holds, pages.active().id, &divider.way, divider.after));
        let response = ui.interact(divider.rect, id, Sense::DRAG);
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
        // line while that is held back by what is too small. And as far from the line as it was
        // pressed, or the line would jump under it by a mere click.
        let pressed = ui.input(|i| i.pointer.press_origin()).filter(|_| response.drag_started());
        if let Some(p) = pressed {
            ui.data_mut(|d| d.insert_temp(id, p - c));
        }
        if let Some(p) = response.interact_pointer_pos().filter(|_| response.dragged()) {
            let p = p - ui.data(|d| d.get_temp::<Vec2>(id)).unwrap_or_default();
            let by = if divider.down { p.y - c.y } else { p.x - c.x };
            pages.active_mut().move_divider(divider, by, area);
            ui.ctx().request_repaint();
        }
        let cursor = match divider.down {
            true => CursorIcon::ResizeVertical,
            false => CursorIcon::ResizeHorizontal,
        };
        let hint = tr!("analysis-divider.hint", holds = holds);
        response.on_hover_cursor(cursor).hint(hint);
    }
}

impl Room<'_> {
    /// Where something is dropped at `p`: on the name of a tab, or somewhere on the page. `refuse`
    /// says why it cannot be put together with an item, where it is not refused anyway.
    fn aim_at(
        &self,
        p: Pos2,
        what: Dragged,
        refuse: impl FnOnce(Dragged, ItemId) -> Option<Refused>,
    ) -> Option<Aim> {
        let room = self.area;
        let page = self.pages.active();
        let on_tab = self.tabs.iter().find(|(_, rect, _)| rect.contains(p));
        let (id, place) = if let Some((id, ..)) = on_tab {
            (*id, Place::Anywhere)
        } else if !room.contains(p) {
            return None;
        } else if let Dragged::Axis(id, _) = what {
            let place = self.axis_place(p, id)?;
            (page.id, place)
        } else if self.items.is_empty() {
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
            let several = self.items.len() > 1;
            let place = match (edge.filter(|_| several), self.items.iter()) {
                (Some(side), _) => Place::Edge(side),
                (None, mut items) => {
                    let (it, rect) = items.find(|(_, rect)| rect.contains(p))?;
                    let part = (p - rect.min) / rect.size();
                    let near = [
                        (part.x, Side::Left),
                        (1.0 - part.x, Side::Right),
                        (part.y, Side::Top),
                        (1.0 - part.y, Side::Bottom),
                    ];
                    let near = near.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
                    match near.filter(|(part, _)| *part < QUARTER) {
                        Some((_, side)) => {
                            self.axis_place(p, *it).unwrap_or(Place::Beside(*it, side))
                        }
                        None => self
                            .axis_place(p, *it)
                            .or_else(|| self.pane_place(p, *it))
                            .unwrap_or(Place::Join(*it)),
                    }
                }
            };
            (page.id, place)
        };
        let refused = match (self.pages.dropped(what, id, place, room.size()), place) {
            (Err(why), _) => Some(why),
            (
                Ok(_),
                Place::Join(onto) | Place::JoinPlot(onto) | Place::JoinAxis { item: onto, .. },
            ) => refuse(what, onto),
            (Ok(_), _) => None,
        };
        Some(Aim { page: id, place, refused })
    }

    fn axis_place(&self, p: Pos2, item: ItemId) -> Option<Place> {
        let figs = self.figs?;
        let drawn = self.drawn.iter().find(|it| it.id == item)?;
        for row in &drawn.rows {
            if !row.figure.contains(p) {
                continue;
            }
            let fig = figs.get(&row.id)?;
            let scene = fig.view.last_scene()?;
            let (axis, rect) = crate::figure::y_axis_hit(scene, p - row.figure.min)?;
            let onto = match axis {
                crate::figure::YAxisHit::Common => fig.lines.first().map(|(k, _)| *k),
                crate::figure::YAxisHit::Line(line) => {
                    fig.lines.iter().find(|(_, l)| *l == line).map(|(k, _)| *k)
                }
            };
            let side = crate::figure::axis_side(rect, (p - row.figure.min).x);
            return Some(Place::JoinAxis { item, onto, side });
        }
        None
    }

    fn pane_place(&self, p: Pos2, item: ItemId) -> Option<Place> {
        let drawn = self.drawn.iter().find(|it| it.id == item)?;
        drawn
            .rows
            .iter()
            .any(|row| row.pane.is_some_and(|pane| pane.contains(p)))
            .then_some(Place::JoinPlot(item))
    }

    fn pane_rect(&self, item: ItemId) -> Option<Rect> {
        let drawn = self.drawn.iter().find(|it| it.id == item)?;
        let mut rect = Rect::NOTHING;
        for row in &drawn.rows {
            if let Some(pane) = row.pane {
                rect = rect.union(pane);
            }
        }
        rect.is_positive().then_some(rect)
    }

    fn axis_rect(&self, item: ItemId, onto: Option<crate::files::SeriesKey>) -> Option<Rect> {
        let figs = self.figs?;
        let drawn = self.drawn.iter().find(|it| it.id == item)?;
        for row in &drawn.rows {
            let Some(fig) = figs.get(&row.id) else { continue };
            let Some(scene) = fig.view.last_scene() else { continue };
            let hit = match onto {
                None => scene.y_axes.iter().find(|a| a.line < 0),
                Some(key) => {
                    let Some(line) = fig.lines.iter().find(|(k, _)| *k == key).map(|(_, l)| *l)
                    else {
                        continue;
                    };
                    scene
                        .y_axes
                        .iter()
                        .find(|a| {
                            a.line == line
                                || (a.group > 0
                                    && fig.lines.iter().any(|(k, l)| *k == key && *l == a.line))
                        })
                        .or_else(|| scene.y_axes.iter().find(|a| a.line < 0))
                }
            };
            let Some(hit) = hit else { continue };
            let r = hit.rect;
            return Some(Rect::from_min_size(
                row.figure.min + egui::Vec2::new(r.x as f32, r.y as f32),
                egui::Vec2::new(r.width as f32, r.height as f32),
            ));
        }
        None
    }
}

impl Hand {
    pub fn take(&mut self, drag: Drag) {
        *self = Hand { drag: Some(drag), ..Hand::default() };
    }

    /// Show where what is dragged would go, and put it there once it is let go. `refuse` says why it
    /// cannot be put together with an item.
    pub fn carry(
        &mut self,
        ui: &mut Ui,
        room: &Room<'_>,
        refuse: impl FnOnce(Dragged, ItemId) -> Option<Refused>,
        acts: &mut Vec<Action>,
    ) {
        let Some(drag) = self.drag.clone() else { return };
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            *self = Hand::default();
            return;
        }
        let pointer = ui.input(|i| i.pointer.latest_pos());
        // Held for long it is dragged, too: let go where it was pressed, it stays where it is.
        let pressed = ui.input(|i| i.pointer.press_origin());
        self.moved |= pointer.zip(pressed).is_some_and(|(p, from)| p.distance(from) > MOVED);
        if !self.moved {
            self.drag = (!ui.input(|i| i.pointer.any_released())).then_some(drag);
            return;
        }
        self.aim = pointer.and_then(|p| room.aim_at(p, drag.what, refuse));
        // Held over a tab, that opens: what is dragged can then be put where it is to be.
        let on_tab = pointer.and_then(|p| {
            let tab = room.tabs.iter().find(|(_, rect, _)| rect.contains(p))?;
            Some(tab.0).filter(|id| *id != room.pages.active().id)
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
            let area = room.area;
            let of =
                |id: ItemId| room.items.iter().find(|(it, _)| *it == id).map(|(_, rect)| *rect);
            let tab = || room.tabs.iter().find(|(id, ..)| *id == aim.page).map(|t| t.1);
            let holds = room.pages.holds;
            let [all, join, here] = match holds {
                Holds::Plots => {
                    [tr!("analysis-all-plots"), tr!("plots-drop-group"), tr!("analysis-plot-here")]
                }
                Holds::Tables => [
                    tr!("analysis-all-tables"),
                    tr!("analysis-into-table"),
                    tr!("analysis-put-here"),
                ],
            };
            let (rect, says) = match aim.place {
                Place::Beside(id, side) => {
                    (of(id).map(|rect| side.of(rect, 0.5)), tr!("analysis-split"))
                }
                Place::Edge(side) => (Some(side.of(area, 0.25)), all),
                Place::Join(id) => (of(id), join),
                Place::JoinPlot(id) => (room.pane_rect(id).or_else(|| of(id)), join),
                Place::JoinAxis { item, onto, side } => {
                    let rect = room
                        .axis_rect(item, onto)
                        .map(|rect| crate::figure::axis_side_rect(rect, side))
                        .or_else(|| of(item));
                    let says = match side {
                        crate::layout::AxisSide::Middle => tr!("plots-drop-axis"),
                        crate::layout::AxisSide::Left | crate::layout::AxisSide::Right => {
                            tr!("plots-drop-axis-new")
                        }
                    };
                    (rect, says)
                }
                Place::Anywhere if room.items.is_empty() && aim.page == room.pages.active().id => {
                    (Some(area), here)
                }
                Place::Anywhere => (tab(), ""),
            };
            let same = aim.refused == Some(Refused::Same);
            if let Some(rect) = rect.filter(|_| !same) {
                let says = aim.refused.map_or(says.to_owned(), |why| why.says(holds));
                if aim.refused.is_none() {
                    paint_target(&painter, t, rect);
                }
                let font = carbon::semibold(carbon::BODY);
                let galley = painter.layout(
                    says.clone(),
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
