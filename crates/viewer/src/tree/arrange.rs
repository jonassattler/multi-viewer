//! What arranges the channels: the tabs they are listed by, and what they are sorted, chosen and
//! colored by, and what their rows say. It is over the list in the left panel, and in Options > Channel
//! Browser, where the same controls set what each is at the start. Files, groups, units and channels each have a color and
//! an icon of their own, in these as in the search. Groups are there where a file that is open has some.

use std::sync::Arc;

use egui::{vec2, CornerRadius, EventFilter, Key, Order, Rect, Sense, Stroke, StrokeKind, Ui};
use egui::{Color32, Galley, Id, Modifiers, Painter, Pos2, Role, Vec2, WidgetInfo};

use crate::carbon::{self, Hint, Icon, SmallTab, Tag, Tokens};
use crate::channels::{Arranged, By, Dimension, Levels};
use crate::tr;

/// How tall the fields are, which is Carbon's small one, and the tags, which is its medium one.
pub const FIELD_H: f32 = 32.0;
pub const PILL_H: f32 = 24.0;
/// How tall a block is that is dragged into an order.
const BLOCK_H: f32 = 24.0;
/// Around the text in a field.
const FIELD_PAD: f32 = 8.0;
const ICON: f32 = 16.0;

/// Which of those that the user puts together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    View,
    Sort,
    Color,
    Label,
}

/// Where the controls were drawn, for the tests.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub views: Vec<(By, Rect)>,
    pub sort: Option<Rect>,
    pub tabs: Option<Rect>,
    /// The entries of the list that is open.
    pub entries: Vec<(String, Rect)>,
    pub blocks: Vec<(Which, Dimension, Rect)>,
    /// What says of a block that it can be dragged.
    pub grips: Vec<(Which, Dimension, Rect)>,
    /// Between each two blocks: whether that is a step from one that is on to the next.
    pub steps: Vec<(Which, bool, Rect)>,
}

impl Drawn {
    pub fn block(&self, which: Which, dimension: Dimension) -> Option<Rect> {
        let is = |(of, d, _): &&(Which, Dimension, Rect)| (*of, *d) == (which, dimension);
        self.blocks.iter().find(is).map(|(.., rect)| *rect)
    }

    pub fn view(&self, by: By) -> Option<Rect> {
        self.views.iter().find(|(is, _)| *is == by).map(|(_, rect)| *rect)
    }
}

/// The color that something of a dimension has everywhere.
pub fn tag(dimension: Dimension, t: &Tokens) -> Tag {
    match dimension {
        Dimension::File => t.tag_magenta,
        Dimension::Group => t.tag_purple,
        Dimension::Unit => t.tag_green,
        Dimension::Channel => t.tag_blue,
    }
}

pub fn icon(dimension: Dimension) -> Icon {
    match dimension {
        Dimension::File => Icon::Document,
        Dimension::Group => Icon::Folder,
        Dimension::Unit => Icon::Ruler,
        Dimension::Channel => Icon::Activity,
    }
}

/// What all of a dimension are called.
pub fn all_of(dimension: Dimension) -> &'static str {
    match dimension {
        Dimension::File => tr!("tree-files"),
        Dimension::Group => tr!("tree-groups"),
        Dimension::Unit => tr!("tree-units"),
        Dimension::Channel => tr!("tree-channels"),
    }
}

fn called(by: By) -> &'static str {
    match by {
        By::Nothing => tr!("tree-none"),
        By::One(dimension) => all_of(dimension),
        By::Custom => tr!("tree-custom"),
    }
}

/// Have `of` changed by `change`, where what is there to change is `shown`.
fn changed<V: PartialEq + Copy, R>(of: &mut V, shown: V, change: impl FnOnce(&mut V) -> R) -> R {
    let mut value = shown;
    let done = change(&mut value);
    if value != shown {
        *of = value;
    }
    done
}

/// The tabs the channels are listed by. `groups`, in these and in all others, whether there are some.
pub fn views(ui: &mut Ui, by: &mut Arranged, groups: bool, drawn: &mut Drawn) {
    let t = carbon::of(ui);
    let tab = |value: By| {
        let (icon, name, hue) = match value {
            By::Nothing => (Icon::List, tr!("tree-list"), t.icon_primary),
            By::One(dimension) => (icon(dimension), all_of(dimension), tag(dimension, t).icon),
            By::Custom => (Icon::SettingsAdjust, tr!("tree-custom"), t.icon_primary),
        };
        SmallTab { value, icon, name, hue }
    };
    let tabs: Vec<_> = By::there(groups).into_iter().map(tab).collect();
    let shown = by.there(groups).view;
    drawn.views = changed(&mut by.view, shown, |open| carbon::small_tabs(ui, open, &tabs));
}

/// What a field is for and what it is set to, as its text.
fn titled(title: &str, value: &str) -> egui::WidgetText {
    let mut job = egui::text::LayoutJob::default();
    for (text, font) in [
        (format!("{title}: "), carbon::sans(carbon::LABEL)),
        (value.to_owned(), carbon::semibold(carbon::LABEL)),
    ] {
        job.append(&text, 0.0, egui::TextFormat::simple(font, Color32::PLACEHOLDER));
    }
    job.into()
}

/// How wide the fields for what is sorted by and for the tabs are in `room`: as wide as whatever they
/// can be set to needs, for nothing to move when they are, or less where there is not the room.
pub fn fields(ui: &Ui, room: f32, groups: bool) -> [f32; 2] {
    let wide = |title: &str, values: &[&str]| {
        let text = |value: &&str| {
            let text = titled(title, value);
            let style = egui::TextStyle::Button;
            let galley = text.into_galley(ui, Some(egui::TextWrapMode::Extend), 0.0, style);
            galley.size().x
        };
        let text = values.iter().map(text).fold(0.0, f32::max);
        text.ceil() + 2.0 * FIELD_PAD + 8.0 + 16.0
    };
    let all: Vec<&str> = By::there(groups).into_iter().map(called).collect();
    let (sorts, tabs) =
        (wide(tr!("tree-sort"), &all), wide(tr!("tree-tabs"), &all[..all.len() - 1]));
    let all = sorts + tabs;
    // What is left over is for both.
    let more = ((room - all) / 2.0).max(0.0);
    if all > room {
        [room * sorts / all, room * tabs / all]
    } else {
        [sorts + more, tabs + more]
    }
}

/// What the channels are sorted by, and which way round.
pub fn sort(ui: &mut Ui, by: &mut Arranged, groups: bool, width: f32, drawn: &mut Drawn) {
    let shown = by.there(groups).sort;
    let field = carbon::Dropdown::new("tree sort", titled(tr!("tree-sort"), called(shown)))
        .width(width)
        .height(FIELD_H)
        .pad(FIELD_PAD)
        .show(ui, |ui| {
            for one in By::there(groups) {
                let entry =
                    changed(&mut by.sort, shown, |sort| carbon::option(ui, sort, one, called(one)));
                drawn.entries.push((called(one).to_owned(), entry.rect));
            }
            carbon::menu_divider(ui);
            ui.add_enabled_ui(shown != By::Nothing, |ui| {
                for (down, name) in [(false, tr!("tree-ascending")), (true, tr!("tree-descending"))]
                {
                    let entry = carbon::option(ui, &mut by.descending, down, name);
                    drawn.entries.push((name.to_owned(), entry.rect));
                }
            });
        });
    drawn.sort = Some(field.rect);
    field.hint(tr!("tree-sort.hint"));
}

/// Of which dimension the values are there to choose from.
pub fn tabs(ui: &mut Ui, by: &mut Arranged, groups: bool, width: f32, drawn: &mut Drawn) {
    let shown = by.there(groups).tabs;
    let called = |tabs: Option<Dimension>| called(tabs.map_or(By::Nothing, By::One));
    let field = carbon::Dropdown::new("tree tabs", titled(tr!("tree-tabs"), called(shown)))
        .width(width)
        .height(FIELD_H)
        .pad(FIELD_PAD)
        .show(ui, |ui| {
            let all = Dimension::there(groups).into_iter().map(Some);
            for one in std::iter::once(None).chain(all) {
                let entry =
                    changed(&mut by.tabs, shown, |tabs| carbon::option(ui, tabs, one, called(one)));
                drawn.entries.push((called(one).to_owned(), entry.rect));
            }
        });
    drawn.tabs = Some(field.rect);
    field.hint(tr!("tree-tabs.hint"));
}

/// The corners of a block: one is dragged and put in an order, and is not to be taken for a tag, which
/// is round at its ends and only clicked.
const ROUND: CornerRadius = CornerRadius::same(4);

/// What is on a block after what it is dragged by, which is on each of them however little room there is,
/// and what is around that.
#[derive(Clone, Copy)]
struct Look {
    icon: bool,
    name: bool,
    /// Before the grip, how wide that is, between two parts, and after the last of them.
    start: f32,
    grip: f32,
    gap: f32,
    end: f32,
    /// Between two blocks, where a chevron has its place.
    between: f32,
}

impl Look {
    const ROOMY: Look =
        Look { icon: true, name: true, start: 4.0, grip: 10.0, gap: 4.0, end: 6.0, between: 16.0 };
    /// As close as the parts can be: there is nothing at either side of a grip in its icon.
    const TIGHT: Look =
        Look { start: 3.0, grip: 8.0, gap: 3.0, end: 4.0, between: 12.0, ..Look::ROOMY };
    /// From the one that needs the most room to the one that needs the least.
    const ALL: [Look; 5] = [
        Look::ROOMY,
        Look { icon: false, ..Look::ROOMY },
        Look { icon: false, ..Look::TIGHT },
        Look { name: false, ..Look::ROOMY },
        Look { name: false, ..Look::TIGHT },
    ];

    /// How large a block is whose name is so wide.
    fn size(self, name: f32) -> Vec2 {
        let icon = if self.icon { self.gap + ICON } else { 0.0 };
        let name = if self.name { self.gap + name } else { 0.0 };
        vec2((self.start + self.grip + icon + name + self.end).ceil(), BLOCK_H)
    }
}

/// Draw the block of a dimension, its `name` set already, and tell where its grip is.
fn paint_block(
    p: &Painter,
    rect: Rect,
    look: Look,
    (dimension, name): (Dimension, Arc<Galley>),
    (on, hovered): (bool, bool),
    t: &Tokens,
) -> Rect {
    let tag = tag(dimension, t);
    let (fill, ink, icon_ink) = match (on, hovered) {
        (true, false) => (tag.background, tag.text, tag.text),
        (true, true) => (tag.hover, tag.text, tag.text),
        (false, false) => (Color32::TRANSPARENT, t.text_secondary, tag.icon),
        (false, true) => (t.background_hover, t.text_primary, tag.icon),
    };
    p.rect_filled(rect, ROUND, fill);
    if !on {
        p.rect_stroke(rect, ROUND, Stroke::new(1.0, t.border_strong_01), StrokeKind::Inside);
    }
    let mut left = rect.left() + look.start;
    let mut next = |width: f32| {
        let at = Pos2::new(left + width / 2.0, rect.center().y);
        left += width + look.gap;
        at
    };
    let icon_at = |at: Pos2| Rect::from_center_size(at, Vec2::splat(ICON));
    let grip = icon_at(next(look.grip));
    carbon::paint_icon(p, grip, Icon::Draggable, ink);
    if look.icon {
        carbon::paint_icon(p, icon_at(next(ICON)), icon(dimension), icon_ink);
    }
    if look.name {
        let left = next(name.size().x).x - name.size().x / 2.0;
        carbon::paint_centred(p, left, rect.center().y, name, 0.0, ink);
    }
    grip
}

/// Whether what is before the block at `i` leads on in the order of those that are `on`: not before the
/// first of them, nor after the last, nor between two that are off.
fn is_step(on: &[bool], i: usize) -> bool {
    let (before, after) = on.split_at(i);
    before.contains(&true) && after.contains(&true) && (on[i - 1] || on[i])
}

/// The dimensions as blocks: a click switches one on or off, and they are dragged into an order. The
/// arrows do that for the one that has the focus. Between any two is a chevron, which is faint where it is
/// no step of the order. They take what room there is, and never more: the less there is the less is on
/// them.
pub fn levels(ui: &mut Ui, which: Which, levels: &mut Levels, groups: bool, drawn: &mut Drawn) {
    let t = carbon::of(ui);
    let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), BLOCK_H), Sense::hover());
    // Where in the order those are that there are.
    let there = Dimension::there(groups);
    let places: Vec<usize> =
        (0..levels.0.len()).filter(|i| there.contains(&levels.0[*i].0)).collect();
    let names: Vec<_> = places
        .iter()
        .map(|i| {
            let (name, font) = (all_of(levels.0[*i].0).to_owned(), carbon::sans(carbon::LABEL));
            ui.painter().layout_no_wrap(name, font, Color32::PLACEHOLDER)
        })
        .collect();
    let fits = |look: &Look| {
        let blocks: f32 = names.iter().map(|name| look.size(name.size().x).x).sum();
        blocks + (names.len() as f32 - 1.0) * look.between <= all.width()
    };
    let look = Look::ALL.into_iter().find(fits).unwrap_or(Look::ALL[Look::ALL.len() - 1]);
    let between = look.between;

    let id = ui.scope_id().with(("levels", which));
    let mut left = all.left();
    let rects: Vec<Rect> = names
        .iter()
        .map(|name| {
            let rect = Rect::from_min_size(Pos2::new(left, all.top()), look.size(name.size().x));
            left = rect.right() + between;
            rect
        })
        .collect();
    let (mut clicked, mut moved, mut aim) = (None, None, None);
    let all_on: Vec<bool> = places.iter().map(|i| levels.0[*i].1).collect();
    for (i, (name, &rect)) in names.iter().zip(&rects).enumerate() {
        let (dimension, on) = levels.0[places[i]];
        drawn.blocks.push((which, dimension, rect));
        let response = ui.interact(rect, id.with(dimension), Sense::click_and_drag());
        if i > 0 {
            let at = Pos2::new(rect.left() - between / 2.0, rect.center().y);
            let at = Rect::from_center_size(at, Vec2::splat(ICON));
            let step = is_step(&all_on, i);
            let ink = if step { t.icon_primary } else { t.icon_disabled };
            carbon::paint_icon(ui.painter(), at, Icon::ChevronRight, ink);
            drawn.steps.push((which, step, at));
        }

        let mut p = ui.painter().clone();
        if response.dragged() {
            p.multiply_opacity(0.5);
        }
        let is = (on, response.hovered());
        let grip = paint_block(&p, rect, look, (dimension, Arc::clone(name)), is, t);
        drawn.grips.push((which, dimension, grip));
        if response.has_focus() {
            p.rect_stroke(rect, ROUND, Stroke::new(2.0, t.focus), StrokeKind::Inside);
            // The arrows are for this, and not to go to another widget.
            let filter = EventFilter { horizontal_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
            let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
            if pressed(Key::ArrowLeft) && i > 0 {
                moved = Some((i, i - 1));
            } else if pressed(Key::ArrowRight) && i + 1 < rects.len() {
                moved = Some((i, i + 1));
            }
        }
        if response.clicked() {
            clicked = Some(dimension);
        }
        if response.dragged() || response.drag_stopped() {
            // Where it would be: after all others whose middle the pointer is beyond.
            if let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) {
                let beyond = |(j, other): &(usize, &Rect)| *j != i && other.center().x < pointer.x;
                let to = rects.iter().enumerate().filter(beyond).count();
                aim = Some((i, to, pointer));
            }
            if response.drag_stopped() {
                moved = aim.take().map(|(from, to, _)| (from, to));
            }
        }
        let name = all_of(dimension);
        response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
        let hint = match look.name {
            true => tr!("tree-levels-hint").to_owned(),
            false => format!("{name}\n{}", tr!("tree-levels-hint")),
        };
        response.on_hover_cursor(egui::CursorIcon::Grab).hint(hint);
    }
    if let Some((from, to, pointer)) = aim {
        if from != to {
            let x = match to > from {
                true => rects[to].right() + between / 2.0,
                false => (rects[to].left() - between / 2.0).max(all.left() + 1.0),
            };
            let line = Stroke::new(2.0, t.interactive);
            ui.painter().vline(x.min(all.right() - 1.0), all.y_range(), line);
        }
        let layer = egui::LayerId::new(Order::Tooltip, Id::unique("held block"));
        // All of it, held by its grip.
        let ((dimension, on), name, look) =
            (levels.0[places[from]], Arc::clone(&names[from]), Look::ROOMY);
        let held = vec2(look.start + look.grip / 2.0, BLOCK_H / 2.0);
        let held = Rect::from_min_size(pointer - held, look.size(name.size().x));
        let p = ui.ctx().layer_painter(layer);
        p.add(ui.visuals().popup_shadow.as_shape(held, ROUND));
        p.rect_filled(held, ROUND, t.layer_01);
        paint_block(&p, held, look, (dimension, name), (on, false), t);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if let Some(dimension) = clicked {
        levels.toggle(dimension);
    }
    if let Some((from, to)) = moved {
        levels.put(places[from], places[to]);
    }
    if clicked.is_some() || moved.is_some() {
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::is_step;

    #[test]
    fn a_chevron_is_faint_where_it_leads_from_nothing_or_to_nothing() {
        let steps = |on: [u8; 4]| {
            let on = on.map(|on| on == 1);
            let all: String = (1..4).map(|i| if is_step(&on, i) { '>' } else { '.' }).collect();
            all
        };
        assert_eq!(steps([1, 1, 1, 1]), ">>>");
        assert_eq!(steps([0, 0, 0, 0]), "...");
        assert_eq!(steps([0, 1, 1, 0]), ".>.");
        assert_eq!(steps([0, 1, 0, 1]), ".>>");
        assert_eq!(steps([1, 0, 0, 1]), ">.>", "between two that are off");
        assert_eq!(steps([1, 0, 0, 0]), "...");
        assert_eq!(steps([0, 0, 0, 1]), "...");
    }
}
