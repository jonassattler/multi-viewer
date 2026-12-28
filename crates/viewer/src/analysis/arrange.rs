//! The list in the header of a group that says how its plots are to one another, and which axes they
//! have in common: a small drawing of each way, in the colours of the plots, with what it is called
//! and what it is good for. A group over time has the same list, with those ways that there are
//! while all plots are over one time; and Plot Settings have both, for the groups to come.

use egui::epaint::Mesh;
use egui::text::LayoutJob;
use egui::{vec2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, UiBuilder, Vec2};

use crate::app::App;
use crate::carbon::{self, Dropdown, Hint};
use crate::files::SeriesKey;
use crate::layout::{Arrangement, GroupMode, Item};
use crate::tr;

/// The drawing in the list, and the one in the header.
const DRAWING: Vec2 = vec2(72.0, 44.0);
const SMALL: Vec2 = vec2(28.0, 16.0);
/// Between that and what is written beside it.
const BESIDE: f32 = 8.0;
/// An entry of the list, and a heading in it.
const ENTRY_H: f32 = 56.0;
const HEADING_H: f32 = 28.0;
const FOOT_H: f32 = 32.0;
const PAD: f32 = 16.0;
/// Around the text in the header.
const FIELD_PAD: f32 = 8.0;

/// The parts of the list, each with what is in it.
type Parts = &'static [(Option<Part>, &'static [Arrangement])];

const ON_A_PAGE: Parts = &[
    (Some(Part::Stacked), &[Arrangement::Stacked, Arrangement::StackedOwnX]),
    (Some(Part::Beside), &[Arrangement::Beside, Arrangement::BesideCommonX]),
    (
        Some(Part::Together),
        &[
            Arrangement::Together,
            Arrangement::TogetherOwnY,
            Arrangement::TogetherOwnX,
            Arrangement::TogetherOwnXY,
        ],
    ),
];
/// So few that they need no headings.
const OVER_TIME: Parts =
    &[(None, &[Arrangement::Stacked, Arrangement::Together, Arrangement::TogetherOwnY])];

/// Which ways there are to pick from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ways {
    /// In the Analysis tab all of them.
    OnAPage,
    /// Over time those that differ in y, as x is the same time for all: the [`GroupMode`]s.
    OverTime,
}

impl Ways {
    fn parts(self) -> Parts {
        match self {
            Ways::OnAPage => ON_A_PAGE,
            Ways::OverTime => OVER_TIME,
        }
    }

    fn all(self) -> impl Iterator<Item = Arrangement> {
        self.parts().iter().flat_map(|(_, all)| all.iter().copied())
    }

    fn mode(self, of: Arrangement) -> Option<GroupMode> {
        GroupMode::like(of).filter(|_| self == Ways::OverTime)
    }

    /// What the field says of it.
    pub fn label(self, of: Arrangement) -> &'static str {
        self.mode(of).map_or_else(|| label(of), GroupMode::label)
    }

    /// What it is called in the list, and what one gets.
    fn says(self, of: Arrangement) -> [&'static str; 2] {
        self.mode(of).map_or_else(|| says(of), |mode| [mode.label(), mode.hint()])
    }

    fn part_of(self, of: Arrangement) -> Option<Part> {
        self.parts().iter().find(|(_, all)| all.contains(&of)).and_then(|(part, _)| *part)
    }
}

/// Which plots are arranged like that.
#[derive(Clone, Copy)]
pub enum Plots<'a> {
    /// Those of a group.
    Of(&'a App, &'a Item),
    /// Any there will be, in the colours of a palette.
    Any(&'a [Color32]),
}

/// How the plots of a group are to one another.
#[derive(Clone, Copy)]
enum Part {
    Stacked,
    Beside,
    Together,
}

impl Part {
    fn label(self) -> &'static str {
        match self {
            Part::Stacked => tr!("analysis-part-stacked"),
            Part::Beside => tr!("analysis-part-beside"),
            Part::Together => tr!("analysis-part-together"),
        }
    }
}

/// What the header says of it.
fn label(of: Arrangement) -> &'static str {
    match of {
        Arrangement::Stacked => tr!("analysis-stacked"),
        Arrangement::StackedOwnX => tr!("analysis-stacked-own-x"),
        Arrangement::Beside => tr!("analysis-beside"),
        Arrangement::BesideCommonX => tr!("analysis-beside-common-x"),
        Arrangement::Together => tr!("analysis-together"),
        Arrangement::TogetherOwnY => tr!("analysis-together-own-y"),
        Arrangement::TogetherOwnX => tr!("analysis-together-own-x"),
        Arrangement::TogetherOwnXY => tr!("analysis-together-own-xy"),
    }
}

/// What it is called in its part of the list, and what one gets.
fn says(of: Arrangement) -> [&'static str; 2] {
    match of {
        Arrangement::Stacked => [tr!("analysis-axes-common-x"), tr!("analysis-stacked.hint")],
        Arrangement::StackedOwnX => {
            [tr!("analysis-axes-own-x"), tr!("analysis-stacked-own-x.hint")]
        }
        Arrangement::Beside => [tr!("analysis-axes-common-y-own-x"), tr!("analysis-beside.hint")],
        Arrangement::BesideCommonX => {
            [tr!("analysis-axes-common"), tr!("analysis-beside-common-x.hint")]
        }
        Arrangement::Together => [tr!("analysis-axes-common"), tr!("analysis-together.hint")],
        Arrangement::TogetherOwnY => {
            [tr!("analysis-axes-common-x-own-y"), tr!("analysis-together-own-y.hint")]
        }
        Arrangement::TogetherOwnX => {
            [tr!("analysis-axes-common-y-own-x"), tr!("analysis-together-own-x.hint")]
        }
        Arrangement::TogetherOwnXY => {
            [tr!("analysis-axes-own"), tr!("analysis-together-own-xy.hint")]
        }
    }
}

impl Plots<'_> {
    /// What is special about it for these plots, instead of what one gets anyway; and whether they
    /// cannot be arranged like that.
    fn special(self, ways: Ways, of: Arrangement) -> Option<(&'static str, bool)> {
        let Plots::Of(app, item) = self else { return None };
        let lines = item.members.iter().filter(|&&key| !app.is_grid(key)).count();
        if of.in_one() && lines < 2 {
            return Some((tr!("analysis-lines-only"), true));
        }
        let same = |axis: &dyn Fn(SeriesKey) -> super::axes::Along| {
            let mut all = item.members.iter().map(|&key| axis(key));
            all.next().is_none_or(|first| all.all(|other| other.goes_with(&first)))
        };
        if of.side_by_side() && !same(&|key| app.y_axis(key)) {
            return Some((tr!("analysis-same-unit-only"), false));
        }
        if ways == Ways::OnAPage && of.common_x() && !same(&|key| app.x_axis(key)) {
            return Some((tr!("analysis-numbers-x"), false));
        }
        if of.in_one() && of.common_y() && !same(&|key| app.y_axis(key)) {
            return Some((tr!("analysis-numbers-y"), false));
        }
        None
    }
}

/// The colours a drawing is in: those of two plots, and of the axes they have in common.
#[derive(Clone, Copy)]
struct Inks {
    lines: [Color32; 2],
    common: Color32,
}

impl Inks {
    /// Those of the first two plots that have one, as they are drawn, and where there are fewer the
    /// next of the palette. They are the same whatever they are drawn on: an entry of the list is
    /// not to be in others because it is picked, or the pointer is on it.
    fn of(plots: Plots, common: Color32) -> Inks {
        let (mut lines, palette): (Vec<Color32>, Vec<Color32>) = match plots {
            Plots::Of(app, item) => {
                let own = item.members.iter().filter(|&&key| !app.is_grid(key));
                let own = own.filter_map(|&key| app.colour_of(key)).take(2).collect();
                (own, app.colour_choices().into_iter().map(|(.., colour)| colour).collect())
            }
            Plots::Any(palette) => (Vec::new(), palette.to_vec()),
        };
        for ink in palette {
            if lines.len() < 2 && !lines.contains(&ink) {
                lines.push(ink);
            }
        }
        let at = |i: usize| lines.get(i).copied().unwrap_or(common);
        Inks { lines: [at(0), at(1)], common }
    }

    fn all(ink: Color32) -> Inks {
        Inks { lines: [ink; 2], common: ink }
    }
}

/// How high the line of a plot is along a pane, each from 0 to 1. On a common axis each has its part
/// of it, and on one of its own it has all.
fn height(line: usize, x: f32, of: Arrangement) -> f32 {
    let bell = |middle: f32, wide: f32| (-((x - middle) / wide).powi(2)).exp();
    let y = match (line, of.common_x()) {
        (0, true) => bell(0.3, 0.13),
        (0, false) => bell(0.42, 0.24),
        (_, true) => bell(0.62, 0.11) * 0.65 + bell(0.8, 0.09),
        (_, false) => bell(0.32, 0.17) * 0.65 + bell(0.74, 0.15),
    };
    y * if line == 1 && of.common_y() { 0.5 } else { 0.88 }
}

/// Where the numbers of an axis would be: on a common one at the same places for all.
fn ticks(line: Option<usize>) -> &'static [f32] {
    match line {
        None => &[0.2, 0.5, 0.8],
        Some(0) => &[0.3, 0.7],
        Some(_) => &[0.14, 0.38, 0.62, 0.86],
    }
}

/// Draw what plots that are arranged like that look like. In a small drawing there are no ticks.
fn draw(p: &Painter, rect: Rect, of: Arrangement, inks: Inks) {
    let large = rect.height() > 30.0;
    let ppp = p.pixels_per_point();
    let snap = |v: f32| ((v * ppp).round() + 0.5) / ppp;
    let (tick, apart) = if large { (2.5, 5.0) } else { (0.0, 2.0) };
    let axis_ink = |own: bool, line: usize| if own { inks.lines[line] } else { inks.common };
    // An axis along a side of a pane, so many steps out from it.
    let axis = |pane: Rect, down: bool, out: f32, line: Option<usize>| {
        let stroke = Stroke::new(1.0, line.map_or(inks.common, |line| axis_ink(true, line)));
        if down {
            let x = snap(pane.left() - out);
            p.vline(x, pane.top()..=pane.bottom() + if out > 0.0 { 0.0 } else { 0.5 }, stroke);
            for at in ticks(line).iter().filter(|_| large) {
                p.hline(x - tick..=x, snap(pane.bottom() - at * pane.height()), stroke);
            }
        } else {
            let y = snap(pane.bottom() + out);
            p.hline(pane.left()..=pane.right(), y, stroke);
            for at in ticks(line).iter().filter(|_| large) {
                p.vline(snap(pane.left() + at * pane.width()), y..=y + tick, stroke);
            }
        }
    };
    let line = |pane: Rect, line: usize| {
        const STEPS: usize = 32;
        let at = |i: usize| {
            let x = i as f32 / STEPS as f32;
            let y = height(line, x, of);
            Pos2::new(pane.left() + x * pane.width(), pane.bottom() - y * pane.height())
        };
        let ink = inks.lines[line];
        let mut under = Mesh::default();
        for i in 0..=STEPS {
            under.colored_vertex(at(i), ink.gamma_multiply(0.18));
            under.colored_vertex(Pos2::new(at(i).x, pane.bottom()), ink.gamma_multiply(0.18));
        }
        for i in 0..STEPS as u32 {
            under.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
            under.add_triangle(2 * i + 1, 2 * i + 2, 2 * i + 3);
        }
        p.add(Shape::mesh(under));
        let stroke = Stroke::new(if large { 1.5 } else { 1.0 }, ink);
        p.add(Shape::line((0..=STEPS).map(at).collect(), stroke));
    };
    let own = |yes: bool, line: usize| (!yes).then_some(line);
    if of.in_one() {
        // Room for the axes: one or two of them at the left, and below.
        let left = tick + if of.common_y() { 0.0 } else { tick + apart };
        let below = tick + if of.common_x() { 0.0 } else { tick + apart };
        let pane =
            Rect::from_min_max(rect.min + vec2(left + 0.5, 0.0), rect.max - vec2(0.0, below + 1.0));
        (0..2).for_each(|i| line(pane, i));
        for (down, common) in [(true, of.common_y()), (false, of.common_x())] {
            axis(pane, down, 0.0, own(common, 0));
            if !common {
                axis(pane, down, tick + apart, Some(1));
            }
        }
        return;
    }
    let gap = if large { 7.0 } else { 4.0 };
    let half = match of.side_by_side() {
        true => vec2((rect.width() - gap) / 2.0, rect.height()),
        false => vec2(rect.width(), (rect.height() - gap) / 2.0),
    };
    let step = if of.side_by_side() { vec2(half.x + gap, 0.0) } else { vec2(0.0, half.y + gap) };
    for i in 0..2 {
        let room = Rect::from_min_size(rect.min + step * i as f32, half);
        let pane =
            Rect::from_min_max(room.min + vec2(tick + 0.5, 0.0), room.max - vec2(0.0, tick + 1.0));
        line(pane, i);
        axis(pane, true, 0.0, own(of.common_y(), i));
        axis(pane, false, 0.0, own(of.common_x(), i));
    }
}

/// How wide the field in a header is: with what is picked in words, for the longest of them, or
/// without.
pub fn width(ui: &Ui, ways: Ways, words: bool) -> f32 {
    let widest = |of| Dropdown::inline_width(ui, ways.label(of), 0.0, carbon::LABEL);
    let text = match words {
        true => ways.all().map(widest).fold(0.0, f32::max) + BESIDE,
        false => Dropdown::inline_width(ui, "", 0.0, carbon::LABEL),
    };
    FIELD_PAD + SMALL.x + text + FIELD_PAD
}

/// The field in the header of a group, and its list while that is open; what was picked in it.
/// Where the entries are goes into `seen`, by their labels.
pub fn field(
    ui: &mut Ui,
    app: &App,
    item: &Item,
    ways: Ways,
    rect: Rect,
    words: bool,
    seen: &mut Vec<(String, Rect)>,
) -> Option<Arrangement> {
    let now = match ways {
        Ways::OnAPage => item.arrangement,
        Ways::OverTime => Arrangement::like(item.mode),
    };
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("arranged", item.id)));
    let says = if words { ways.label(now) } else { "" };
    let field = Dropdown::new(("arrangement", item.id), beside_drawing(says, carbon::LABEL))
        .inline()
        .width(rect.width())
        .height(rect.height())
        .pad(FIELD_PAD)
        .font(carbon::LABEL);
    let (shown, picked) =
        pick(&mut ui, field, (rect, FIELD_PAD), ways, now, Plots::Of(app, item), seen);
    let [name, what] = ways.says(now);
    shown.hint(match ways.part_of(now) {
        Some(part) => tr!("analysis-arrange.hint", part = part.label(), name = name, what = what),
        None => tr!("plots-mode.hint", name = name, what = what),
    });
    picked
}

/// The field of a dialog, `size` large, with what groups will be like in it; where it is.
pub fn field_of_dialog(
    ui: &mut Ui,
    ways: Ways,
    now: &mut Arrangement,
    palette: &[Color32],
    size: Vec2,
    seen: &mut Vec<(String, Rect)>,
) -> Rect {
    let rect = Rect::from_min_size(ui.cursor().min, size);
    let says = beside_drawing(ways.label(*now), carbon::BODY);
    let field = Dropdown::new(("groups are", ways), says).width(size.x).height(size.y).pad(PAD);
    let (shown, picked) = pick(ui, field, (rect, PAD), ways, *now, Plots::Any(palette), seen);
    let rect = shown.rect;
    shown.hint(ways.says(*now)[1]);
    *now = picked.unwrap_or(*now);
    rect
}

/// What the field says, with room before it for the drawing. The ink is the field's.
fn beside_drawing(says: &str, font: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    if !says.is_empty() {
        let format = egui::TextFormat::simple(carbon::sans(font), Color32::PLACEHOLDER);
        job.append(says, SMALL.x + BESIDE, format);
    }
    job
}

/// Such a field, which is at `rect` and has what is in it inset by `pad`, with the list and the
/// drawing of what it is at; and what was picked in that.
fn pick(
    ui: &mut Ui,
    field: Dropdown,
    (rect, pad): (Rect, f32),
    ways: Ways,
    now: Arrangement,
    plots: Plots,
    seen: &mut Vec<(String, Rect)>,
) -> (egui::Response, Option<Arrangement>) {
    let t = carbon::of(ui);
    let mut picked = None;
    let tall = |(part, all): &(Option<Part>, &[Arrangement])| {
        part.map_or(0.0, |_| HEADING_H) + all.len() as f32 * ENTRY_H
    };
    let tall: f32 = ways.parts().iter().map(tall).sum();
    // Where there is more room, below the field or above it.
    let window = ui.ctx().content_rect();
    let most = (window.bottom() - rect.bottom()).max(rect.top() - window.top()) - 8.0;
    let size = vec2(list_width(ui, ways).max(rect.width()), (tall + FOOT_H).min(most));
    let inks = Inks::of(plots, t.icon_secondary);
    let shown = field.list(size).show(ui, |ui| {
        carbon::on_layer(ui);
        for (part, all) in ways.parts() {
            if let Some(part) = part {
                heading(ui, part.label());
            }
            for &of in *all {
                let entry = entry(ui, ways, plots, inks, of, of == now);
                seen.push((ways.label(of).to_owned(), entry.rect));
                if entry.clicked() && of != now {
                    picked = Some(of);
                }
            }
        }
        let (foot, _) = ui.allocate_exact_size(vec2(ui.available_width(), FOOT_H), Sense::hover());
        let ink = carbon::of(ui).text_helper;
        text(
            ui.painter(),
            foot.left() + PAD,
            foot.center().y,
            tr!("analysis-own-axes"),
            carbon::sans(carbon::LABEL),
            ink,
        );
    });
    let at = Pos2::new(shown.rect.left() + pad, shown.rect.center().y - SMALL.y / 2.0);
    draw(ui.painter(), Rect::from_min_size(at, SMALL), now, inks);
    (shown, picked)
}

/// The list is as wide as the longest it says.
fn list_width(ui: &Ui, ways: Ways) -> f32 {
    let wide = |text: &str| {
        let font = carbon::sans(carbon::LABEL);
        ui.painter().layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x
    };
    let special = [tr!("analysis-numbers-x"), tr!("analysis-numbers-y")].map(wide);
    let texts = ways.all().map(|of| wide(ways.says(of)[1])).chain(special);
    let entries = PAD + DRAWING.x + PAD + texts.fold(0.0, f32::max) + PAD + 16.0 + PAD;
    entries.max(PAD + wide(tr!("analysis-own-axes")) + PAD).ceil()
}

fn text(p: &Painter, left: f32, middle: f32, says: &str, font: FontId, ink: Color32) {
    let size = font.size;
    let galley = p.layout_no_wrap(says.to_owned(), font, ink);
    carbon::paint_centred(p, left, middle, galley, size, ink);
}

fn heading(ui: &mut Ui, says: &str) {
    let t = carbon::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADING_H), Sense::hover());
    let font = carbon::semibold(carbon::LABEL);
    text(ui.painter(), rect.left() + PAD, rect.center().y + 2.0, says, font, t.text_secondary);
}

fn entry(
    ui: &mut Ui,
    ways: Ways,
    plots: Plots,
    inks: Inks,
    of: Arrangement,
    picked: bool,
) -> egui::Response {
    let t = carbon::of(ui);
    let special = plots.special(ways, of);
    let cannot = special.is_some_and(|(_, cannot)| cannot);
    let size = vec2(ui.available_width(), ENTRY_H);
    let sense = if cannot { Sense::hover() } else { Sense::click() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let hot = response.hovered() && !cannot;
    let ground = match (picked, hot) {
        (true, true) => t.layer_selected_hover_01,
        (true, false) => t.layer_selected_01,
        (false, true) => t.layer_hover_01,
        (false, false) => t.layer_01,
    };
    let p = ui.painter();
    p.rect_filled(rect, egui::CornerRadius::ZERO, ground);
    let drawing = Rect::from_min_size(
        Pos2::new(rect.left() + PAD, rect.center().y - DRAWING.y / 2.0),
        DRAWING,
    );
    let inks = match cannot {
        true => Inks::all(t.icon_disabled),
        false => inks,
    };
    draw(p, drawing, of, inks);
    let [name, what] = ways.says(of);
    let what = special.map_or(what, |(says, _)| says);
    let [first, second] = match cannot {
        true => [t.text_disabled, t.text_secondary],
        false => [t.text_primary, t.text_secondary],
    };
    let (left, middle) = (drawing.right() + PAD, rect.center().y);
    text(p, left, middle - 9.0, name, carbon::sans(carbon::BODY), first);
    text(p, left, middle + 10.0, what, carbon::sans(carbon::LABEL), second);
    if picked {
        let at = Pos2::new(rect.right() - PAD - 8.0, middle);
        let at = Rect::from_center_size(at, Vec2::splat(16.0));
        carbon::paint_icon(p, at, carbon::Icon::Checkmark, t.icon_primary);
    }
    if response.has_focus() {
        carbon::focus_ring(p, t, rect, false);
    }
    let enabled = ui.is_enabled() && !cannot;
    response.widget_info(|| {
        let says = match ways.part_of(of) {
            Some(part) => format!("{}: {name}. {what}", part.label()),
            None => format!("{name}. {what}"),
        };
        egui::WidgetInfo::selected(egui::accesskit::Role::ListBoxOption, enabled, picked, says)
    });
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_arrangement_is_in_the_list_once() {
        let ways = Ways::OnAPage;
        assert_eq!(ways.all().collect::<Vec<_>>(), Arrangement::ALL);
        for of in Arrangement::ALL {
            let part = ways.part_of(of).unwrap().label();
            let named = part.split([',', ' ']).next().unwrap();
            assert_eq!(of.in_one(), part == "In One Plot");
            assert_eq!(of.side_by_side(), named == "Side");
            // What an axis is called is what it is.
            let [name, _] = ways.says(of);
            let common = name.split("Own").next().unwrap();
            assert_eq!(common.contains('X'), of.common_x(), "{name}");
            assert!(!common.contains('Y') || of.common_y(), "{name}");
        }
    }

    #[test]
    fn over_time_there_are_the_ways_that_leave_x_common() {
        let ways = Ways::OverTime;
        assert_eq!(ways.all().collect::<Vec<_>>(), GroupMode::ALL.map(Arrangement::like));
        for (of, mode) in ways.all().zip(GroupMode::ALL) {
            assert!(of.common_x() && !of.side_by_side(), "{of:?}");
            assert_eq!((ways.label(of), ways.says(of)[0]), (mode.label(), mode.label()));
            assert_eq!(of.common_y(), mode == GroupMode::Same);
        }
    }

    #[test]
    fn a_line_with_axes_of_its_own_fills_them() {
        let most =
            |line, of| (0..=100).map(|i| height(line, i as f32 / 100.0, of)).fold(0.0, f32::max);
        for of in Arrangement::ALL {
            assert!((0.8..=1.0).contains(&most(0, of)), "{of:?}");
            assert_eq!(most(1, of) < 0.6, of.common_y(), "{of:?}");
        }
    }
}
