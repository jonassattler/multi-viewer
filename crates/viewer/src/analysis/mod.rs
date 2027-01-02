//! The Analysis tab: plots whose x is anything, on pages that can be split as one likes.
//!
//! [`layout`] is what is on which page and where; it knows nothing of how that is drawn. [`axes`]
//! is what the plots are over, [`pane`] draws a page and what is done to it with the mouse, [`carry`]
//! is how something is dragged on it, and [`tabs`] is the bar over it, with a tab for each. The KPIs
//! tab ([`crate::kpi`]) has pages too, and shares all of these but the plots.

pub mod arrange;
pub mod axes;
pub mod carry;
pub mod layout;
pub mod pane;
pub mod tabs;

use egui::Vec2;

use crate::app::App;
use crate::files::SeriesKey;
use crate::layout::{Arrangement, Dragged, GroupMode, Item, ItemId};
use layout::{Holds, Page, PageId, Pages, Place};
pub use pane::AnalysisState;

/// What is done to the pages: [`crate::app::Action::Page`].
#[derive(Clone, Debug)]
pub enum Act {
    Add,
    Open(PageId),
    /// Take a page away, with its plots.
    Close(PageId),
    Rename(PageId, String),
    /// Have a page be the one at that place.
    Move(PageId, usize),
    /// Whether plots over the same x move together.
    Link(PageId, bool),
    Put(Dragged, PageId, Place),
    /// Have a plot be the one at that place of its page, counted a row after the other.
    Order(ItemId, usize),
    Arrange(ItemId, Arrangement),
    /// Whether an axis, x or y, is logarithmic.
    Log(ItemId, usize, bool),
}

/// How large a page is taken to be before one was drawn.
const ROOM: Vec2 = Vec2::new(1000.0, 700.0);

impl App {
    /// Whether what is done to a series is done to the page that is open, and not to the plots over
    /// time.
    pub fn on_a_page(&self) -> bool {
        self.tab == crate::tab::Tab::Analysis
    }

    /// Whether a series can be plotted in the tab that is open: over time only what is over time.
    pub fn fits_tab(&self, key: SeriesKey) -> bool {
        !self.on_kpis() && (self.plottable(key) || (self.on_a_page() && self.drawable(key)))
    }

    /// Whether a series is plotted in the tab that is open; in that of the KPIs whether it has any,
    /// or is some.
    pub fn is_plotted(&self, key: SeriesKey) -> bool {
        match self.on_a_page() {
            _ if self.on_kpis() => self.has_kpis(key.into()) || self.kpi.pages.contains(key),
            true => self.analysis.pages.active().contains(key),
            false => self.pane.model.contains(key),
        }
    }

    /// What is plotted in the tab that is open.
    pub fn plotted_here(&self) -> Vec<SeriesKey> {
        match self.on_a_page() {
            _ if self.on_kpis() => {
                let mut all = self.kpi.pages.plotted();
                let of = |key: &SeriesKey| self.result(key.file)?.source.series();
                let sources: Vec<SeriesKey> = all.iter().filter_map(of).collect();
                all.extend(sources);
                all
            }
            true => self.analysis.pages.active().plotted(),
            false => self.pane.model.plotted().collect(),
        }
    }

    /// Something is dragged from elsewhere, to be dropped on what is open.
    pub(crate) fn start_drag(
        &mut self,
        what: Dragged,
        label: crate::names::Name,
        colour: Option<crate::colourmap::Swatch>,
    ) {
        let drag = crate::plot_header::Drag { what, label, colour };
        match self.on_a_page() {
            _ if self.on_kpis() => {
                // It is in one table at a time, from which it is taken.
                let Dragged::Series(key) = what else { return };
                let table = self.kpi.pages.all.iter().find_map(|page| page.item_of(key));
                let what = table.map_or(what, |id| Dragged::Member(id, key));
                self.kpi.hand.take(crate::plot_header::Drag { what, ..drag });
            }
            true => self.analysis.hand.take(drag),
            false => self.pane.start_drag(drag.what, drag.label, drag.colour),
        }
    }

    /// Whether the axes of a plot are logarithmic, x and y: as it was said, or as the scripts of all
    /// of its series say.
    pub(crate) fn logs(&self, item: &Item, members: &[SeriesKey]) -> [bool; 2] {
        [0, 1].map(|axis| {
            let theirs = || members.iter().all(|&key| self.log_of(key)[axis]);
            item.log[axis].unwrap_or_else(theirs)
        })
    }

    pub(crate) fn logs_of(&self, item: &Item) -> [bool; 2] {
        self.logs(item, &item.members)
    }

    /// Plot a series on the page that is open, if it is not there.
    pub(crate) fn plot_here(&mut self, key: SeriesKey) {
        if self.drawable(key) {
            let room = self.analysis.room().unwrap_or(ROOM);
            self.analysis.pages.add(key, room);
        }
    }

    /// Whether a series can be drawn at all: it is of numbers, and no highlights or KPIs.
    pub(crate) fn drawable(&self, key: SeriesKey) -> bool {
        use crate::post::ScriptKind::{Analysis, TimeSeries};
        matches!(self.kind_of(key), TimeSeries | Analysis)
            && self.info(key).is_some_and(|s| s.dtype.is_plottable())
    }

    pub(crate) fn group_here(&mut self, keys: &[SeriesKey], mode: GroupMode) {
        let keys: Vec<SeriesKey> = keys.iter().copied().filter(|&k| self.drawable(k)).collect();
        let room = self.analysis.room().unwrap_or(ROOM);
        if let Some(id) = self.analysis.pages.add_group(&keys, room) {
            self.analysis.pages.arrange(id, Arrangement::like(mode));
            self.tell_x_apart(id);
        }
    }

    /// Arrange a group that was just made of two plots, as far as heat maps can be.
    fn arrange_joined(&mut self, id: ItemId, of: Arrangement) {
        let Some(item) = self.analysis.pages.item(id) else { return };
        let lines = item.members.iter().filter(|&&key| !self.is_grid(key)).count();
        let of = if lines < 2 { of.in_bands() } else { of };
        self.analysis.pages.arrange(id, of);
    }

    /// Give each plot of a group an x of its own where they are not over the same.
    fn tell_x_apart(&mut self, id: ItemId) {
        let Some(item) = self.analysis.pages.item(id) else { return };
        let mut over = item.members.iter().map(|&key| self.x_axis(key));
        let same = over.next().is_none_or(|first| over.all(|x| x.goes_with(&first)));
        let apart = item.arrangement.apart();
        if !same {
            self.analysis.pages.arrange(id, apart);
        }
    }

    pub(crate) fn detach_here(&mut self, id: ItemId, key: SeriesKey) {
        let room = self.analysis.room().unwrap_or(ROOM);
        if let Err(why) = self.analysis.pages.detach(id, key, room) {
            self.notify(why.says(Holds::Plots), false);
        }
    }

    pub(crate) fn ungroup_here(&mut self, id: ItemId) {
        let room = self.analysis.room().unwrap_or(ROOM);
        if let Err(why) = self.analysis.pages.ungroup(id, room) {
            self.notify(why.says(Holds::Plots), false);
        }
    }

    /// Take everything off the page that is open.
    pub(crate) fn clear_page(&mut self) {
        let page: &mut Page = self.analysis.pages.active_mut();
        page.root = None;
    }

    pub(crate) fn act_on_page(&mut self, act: Act) {
        let room = self.analysis.room().unwrap_or(ROOM);
        let usual = self.settings.grouped.analysis;
        let pages: &mut Pages = &mut self.analysis.pages;
        match act {
            Act::Add => {
                pages.add_page();
            }
            Act::Open(id) => pages.open(id),
            Act::Close(id) => pages.remove_page(id),
            Act::Rename(id, name) => pages.rename(id, &name),
            Act::Move(id, to) => pages.move_page(id, to),
            Act::Link(id, yes) => self.analysis.link(id, yes),
            Act::Put(what, page, place) => {
                let keys = match what {
                    Dragged::Series(key)
                        if self.tree.drag_keys.len() > 1 && self.tree.drag_keys.contains(&key) =>
                    {
                        self.tree.drag_keys.clone()
                    }
                    Dragged::Series(key) => vec![key],
                    _ => Vec::new(),
                };
                if !keys.is_empty() {
                    let mut axis_place = place;
                    for key in keys {
                        if !self.drawable(key) {
                            continue;
                        }
                        let one = Dragged::Series(key);
                        let made = match axis_place {
                            Place::Join(onto)
                            | Place::JoinPlot(onto)
                            | Place::JoinAxis { item: onto, .. } => {
                                self.analysis.pages.arrangement_joined(one, onto, usual)
                            }
                            _ => None,
                        };
                        match self.analysis.pages.drop(one, page, axis_place, room) {
                            Ok(id) => {
                                if let Some(made) = made {
                                    self.arrange_joined(id, made);
                                }
                                self.tell_x_apart(id);
                                if let Place::JoinAxis { item, side, .. } = axis_place {
                                    if side != crate::layout::AxisSide::Middle {
                                        axis_place = Place::JoinAxis {
                                            item,
                                            onto: Some(key),
                                            side: crate::layout::AxisSide::Middle,
                                        };
                                    }
                                }
                            }
                            Err(why) => self.notify(why.says(Holds::Plots), false),
                        }
                    }
                    self.tree.drag_keys.clear();
                    return;
                }
                if let Dragged::Series(key) = what {
                    if !self.drawable(key) {
                        return;
                    }
                }
                let made = match place {
                    Place::Join(onto)
                    | Place::JoinPlot(onto)
                    | Place::JoinAxis { item: onto, .. } => {
                        self.analysis.pages.arrangement_joined(what, onto, usual)
                    }
                    _ => None,
                };
                match self.analysis.pages.drop(what, page, place, room) {
                    Ok(id) => {
                        if let Some(made) = made {
                            self.arrange_joined(id, made);
                        }
                        self.tell_x_apart(id);
                    }
                    Err(why) => self.notify(why.says(Holds::Plots), false),
                }
            }
            Act::Order(id, to) => pages.reorder(id, to),
            Act::Arrange(id, arrangement) => pages.arrange(id, arrangement),
            Act::Log(id, axis, yes) => {
                if let Some(item) = pages.item_mut(id) {
                    item.log[axis] = Some(yes);
                }
            }
        }
    }
}
