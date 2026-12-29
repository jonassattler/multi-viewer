//! A range slider: a track that is the whole of something, its ends in brackets, and on it, in
//! brackets of a colour, the window of it that is shown, to be moved and resized. The timeline
//! under the plots is one, lying; how far along a path that window is is one standing up, its
//! beginning at the bottom.
//!
//! Where something is on a track is counted in points from its beginning, whichever way the
//! track runs: only [`Slider::point`] knows which way that is.

use egui::{Color32, CursorIcon, Id, Pos2, Rect, Response, Sense, Ui, Vec2};

use crate::carbon;
use crate::controls::{self, Controls};
use crate::pixels::{fill, Pixels};

/// The arms of the brackets, and how wide the line is that they are.
const ARM: f32 = 5.0;
const BRACKET_W: f32 = 2.0;
/// How far the marks of the steps stay off the sides of the track.
pub(crate) const STEP_INSET: f32 = 5.0;
/// A window is at least as wide as this, or it could not be seen.
const LEAST: f32 = 3.0;
/// How thick the line is that marks something.
const MARK_W: f32 = 2.0;

/// The brackets of a window.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Brackets {
    /// Two, their arms this long.
    Arms(f32),
    /// One bar, the window itself.
    Bar,
}

/// The brackets of a window `width` wide: apart while there is room between their arms, else a
/// frame, and a bar where a frame would have nothing in it.
fn merged(px: Pixels, width: f32) -> Brackets {
    // Two uprights, and as much between them as tells them apart.
    let [bar, arm, gap] = [BRACKET_W, ARM, 3.0].map(|v| px.wide(v));
    if px.less(width, 2.0 * bar + gap) {
        Brackets::Bar
    } else if px.less(width, 2.0 * arm + gap) {
        Brackets::Arms(px.half(width))
    } else {
        Brackets::Arms(arm)
    }
}

/// What of a window a drag has hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Window,
    Start,
    End,
}

/// A drag on a slider: what was grabbed, the window then, and where the pointer was.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hold {
    grab: Grab,
    window: [f64; 2],
    at: f32,
}

/// What moved of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moved {
    Start,
    End,
    Both,
}

/// What is marked on a slider: where that is, and what it says its start and its end are, or
/// what it is at, where that is all there is to say.
#[derive(Clone, Debug, PartialEq)]
pub struct Marked {
    pub rect: Rect,
    pub says: Vec<String>,
}

impl Marked {
    /// What is said of the two ends of it: once, if it is the same.
    pub(crate) fn says([a, b]: [String; 2]) -> Vec<String> {
        if a == b {
            vec![a]
        } else {
            vec![a, b]
        }
    }
}

pub(crate) struct Slider {
    /// Where it is, on the pixels of the screen, as is everything that is painted on it.
    pub track: Rect,
    /// It stands, its beginning at the bottom.
    pub upright: bool,
    /// What it begins and ends at.
    pub whole: [f64; 2],
    px: Pixels,
}

impl Slider {
    /// One in `track`, or as near to that as there are pixels: those that are as thick are so on the
    /// screen too.
    pub fn new(px: Pixels, track: Rect, upright: bool, whole: [f64; 2]) -> Slider {
        let [left, top] = [track.left(), track.top()].map(|v| px.at(v));
        let max = match upright {
            true => Pos2::new(left + px.wide(track.width()), px.at(track.bottom())),
            false => Pos2::new(px.at(track.right()), top + px.wide(track.height())),
        };
        let track = Rect::from_min_max(Pos2::new(left, top), max);
        Slider { track, upright, whole, px }
    }

    /// How long it is.
    pub fn length(&self) -> f32 {
        if self.upright {
            self.track.height()
        } else {
            self.track.width()
        }
    }

    /// The point `along` from its beginning and `across` from its upper side, or its left one.
    fn point(&self, along: f32, across: f32) -> Pos2 {
        if self.upright {
            Pos2::new(self.track.left() + across, self.track.bottom() - along)
        } else {
            Pos2::new(self.track.left() + along, self.track.top() + across)
        }
    }

    /// How far a place in the window is from its beginning.
    fn along(&self, p: Pos2) -> f32 {
        if self.upright {
            self.track.bottom() - p.y
        } else {
            p.x - self.track.left()
        }
    }

    /// How thick it is.
    fn thickness(&self) -> f32 {
        if self.upright {
            self.track.width()
        } else {
            self.track.height()
        }
    }

    fn span(&self) -> f64 {
        self.whole[1] - self.whole[0]
    }

    /// Where a value is, in the window's coordinate along the track.
    pub fn at(&self, value: f64) -> f32 {
        let p = self.point(self.to(value), 0.0);
        if self.upright {
            p.y
        } else {
            p.x
        }
    }

    fn to(&self, value: f64) -> f32 {
        ((value - self.whole[0]) / self.span()) as f32 * self.length()
    }

    fn from(&self, along: f32) -> f64 {
        self.whole[0] + f64::from(along / self.length()) * self.span()
    }

    /// A window as the pointer has it: where it begins and ends on the track.
    fn drawn(&self, [a, b]: [f64; 2]) -> [f32; 2] {
        let end = self.length();
        let (a, b) = (self.to(a).clamp(0.0, end), self.to(b).clamp(0.0, end));
        if b - a < LEAST {
            let c = (a + b) / 2.0;
            [(c - LEAST / 2.0).max(0.0), (c + LEAST / 2.0).min(end)]
        } else {
            [a, b]
        }
    }

    /// A window as it is drawn, which is that on the pixels of the screen.
    fn placed(&self, window: [f64; 2]) -> [f32; 2] {
        let [a, b] = self.drawn(window).map(|v| self.px.at(v));
        let least = self.px.wide(LEAST);
        if self.px.less(b - a, least) {
            let from = a.min(self.length() - least).max(0.0);
            [from, from + least]
        } else {
            [a, b]
        }
    }

    /// What is between two places along it and two across.
    fn part(&self, along: [f32; 2], across: [f32; 2]) -> Rect {
        Rect::from_two_pos(self.point(along[0], across[0]), self.point(along[1], across[1]))
    }

    /// The rectangle of a window on the track.
    pub fn window(&self, window: [f64; 2]) -> Rect {
        self.part(self.placed(window), [0.0, self.thickness()])
    }

    /// A window within the whole, as wide: what the track can show and move.
    fn inside(&self, [a, b]: [f64; 2]) -> [f64; 2] {
        let [e0, e1] = self.whole;
        if b - a >= self.span() {
            [e0, e1]
        } else if a < e0 {
            [e0, e0 + (b - a)]
        } else if b > e1 {
            [e1 - (b - a), e1]
        } else {
            [a, b]
        }
    }

    /// What the pointer does to the window `view`: it drags it, or an edge of it; clicked beside
    /// it, it is there; the wheel zooms it, and a double click has it show everything. What it
    /// is then, and which of its edges that moved.
    pub fn interact(
        &self,
        ui: &Ui,
        id: Id,
        view: [f64; 2],
        hold: &mut Option<Hold>,
        controls: &Controls,
    ) -> (Response, Option<(Moved, [f64; 2])>) {
        let around = if self.upright { Vec2::new(3.0, 4.0) } else { Vec2::new(4.0, 3.0) };
        let response = ui.interact(self.track.expand2(around), id, Sense::click_and_drag());
        let pointer = response.interact_pointer_pos().or(response.hover_pos());
        let pointer = pointer.map(|p| self.along(p));
        let [v0, v1] = view;
        let [a, b] = self.drawn(view);
        // An edge when the pointer is near one -- the nearer, for a narrow window -- else the
        // window when it is in it.
        let near = |p: f32| {
            let (da, db) = ((p - a).abs(), (p - b).abs());
            if da.min(db) <= 5.0 {
                Some(if da < db || (da == db && p < (a + b) / 2.0) {
                    Grab::Start
                } else {
                    Grab::End
                })
            } else if p > a && p < b {
                Some(Grab::Window)
            } else {
                None
            }
        };
        let [e0, e1] = self.whole;
        let span = self.span();
        let min = span * 1e-9;
        let mut moved = None;
        if response.drag_started() {
            // Where the button went down: egui calls it a drag only once the pointer has moved
            // some pixels, by when it may be off the edge that was grabbed.
            let origin = ui.input(|i| i.pointer.press_origin()).map(|p| self.along(p));
            if let Some(p) = origin.or(pointer) {
                // What the window shows of the whole, as it is drawn: an edge drawn at the end
                // of the track is moved from there, not from past it.
                let mut start = [self.from(a).max(e0), self.from(b).min(e1)];
                if start[1] - start[0] < min {
                    start = self.inside(view);
                }
                let grab = near(p).unwrap_or_else(|| {
                    // Outside the window: centre it there, then drag it.
                    let half = (start[1] - start[0]) / 2.0;
                    let c = self.from(p);
                    start = self.inside([c - half, c + half]);
                    moved = Some((Moved::Both, start));
                    Grab::Window
                });
                *hold = Some(Hold { grab, window: start, at: p });
            }
        }
        if response.dragged() {
            if let (Some(h), Some(p)) = (*hold, pointer) {
                let d = f64::from((p - h.at) / self.length()) * span;
                let [s0, s1] = h.window;
                moved = Some(match h.grab {
                    Grab::Window => {
                        let d = d.clamp((e0 - s0).min(0.0), (e1 - s1).max(0.0));
                        (Moved::Both, [s0 + d, s1 + d])
                    }
                    Grab::Start => (Moved::Start, [(s0 + d).min(s1 - min).max(e0), s1]),
                    Grab::End => (Moved::End, [s0, (s1 + d).max(s0 + min).min(e1)]),
                });
            }
        }
        if response.drag_stopped() {
            *hold = None;
        }
        if response.clicked() {
            if let Some(p) = pointer.filter(|p| near(*p).is_none()) {
                let half = (v1 - v0).min(span) / 2.0;
                let c = self.from(p);
                moved = Some((Moved::Both, self.inside([c - half, c + half])));
            }
        }
        if response.double_clicked() {
            moved = Some((Moved::Both, [e0, e1]));
        }
        if response.hovered() {
            let notches = ui.input(|i| i.events.iter().map(controls::notches).sum());
            let notches = controls.turned(notches);
            if notches.abs() > 0.01 {
                let about = pointer.map_or((v0 + v1) / 2.0, |p| self.from(p));
                let factor = 0.85f64.powf(f64::from(notches));
                let window = [about + (v0 - about) * factor, about + (v1 - about) * factor];
                moved = Some((Moved::Both, self.inside(window)));
            }
        }
        // While the button is held it is what that has hold of, wherever the pointer has got to: it
        // is ahead of an edge that it drags, and past one that can go no farther.
        let pressed = response.is_pointer_button_down_on();
        let origin = ui.input(|i| i.pointer.press_origin()).filter(|_| pressed);
        let over = match hold.filter(|_| response.dragged()) {
            Some(hold) => Some(hold.grab),
            None => origin.map(|p| self.along(p)).or(pointer).and_then(near),
        };
        let cursor = match over {
            Some(Grab::Start | Grab::End) if self.upright => CursorIcon::ResizeVertical,
            Some(Grab::Start | Grab::End) => CursorIcon::ResizeHorizontal,
            Some(Grab::Window) => CursorIcon::Grab,
            None => CursorIcon::PointingHand,
        };
        (response.on_hover_and_drag_cursor(cursor), moved)
    }

    /// Where something is that is marked: a line across the track, or all there is between two
    /// places, if it goes from one to the other.
    pub fn marked(&self, [a, b]: [f64; 2], lasts: bool) -> Rect {
        let along = if lasts {
            self.placed([a, b])
        } else {
            let wide = self.px.wide(MARK_W);
            let from = self.to(a) - wide / 2.0;
            let from = self.px.at(from.clamp(0.0, (self.length() - wide).max(0.0)));
            [from, from + wide]
        };
        self.part(along, [0.0, self.thickness()])
    }

    /// Paint that, over everything else on it.
    pub fn paint_mark(&self, ui: &Ui, rect: Rect, ink: Color32) {
        let (p, t) = (ui.painter(), carbon::of(ui));
        let [wide, off] = [MARK_W, 1.0].map(|v| self.px.wide(v));
        let (along, across, long) = if self.upright {
            (Vec2::Y, Vec2::new(rect.width(), wide), rect.height())
        } else {
            (Vec2::X, Vec2::new(wide, rect.height()), rect.width())
        };
        // Off what is beside it, which may be of the same colour.
        fill(p, [rect.expand2(along * off)], t.field_01);
        if !self.px.less(2.0 * wide, long) {
            fill(p, [rect], ink);
            return;
        }
        fill(p, [rect], ink.gamma_multiply(0.45));
        let ends = [rect.min, rect.max - across];
        fill(p, ends.map(|at| Rect::from_min_size(at, across)), ink);
    }

    /// The track itself, under everything on it: of the colour of a field, which is another one in a
    /// menu.
    pub fn paint_ground(&self, ui: &Ui) {
        let ground = ui.visuals().text_edit_bg_color.unwrap_or(carbon::of(ui).field_01);
        fill(ui.painter(), [self.track], ground);
    }

    /// The pieces of a bracket at `x`, opening to the end with `way` 1 and to the beginning with -1:
    /// its upright, and its arms, which are `arm` long with that. All are `wide`.
    fn bracket(&self, x: f32, way: f32, arm: f32, wide: f32) -> [Rect; 3] {
        let thick = self.thickness();
        let arms = [x + way * wide, x + way * arm.max(wide)];
        [
            self.part([x, arms[0]], [0.0, thick]),
            self.part(arms, [0.0, wide]),
            self.part(arms, [thick - wide, thick]),
        ]
    }

    /// Those of a window, with arms that are `arm` long.
    fn brackets(&self, [a, b]: [f32; 2], arm: f32, wide: f32) -> impl Iterator<Item = Rect> {
        self.bracket(a, 1.0, arm, wide).into_iter().chain(self.bracket(b, -1.0, arm, wide))
    }

    /// The window `view` over the colours of a colour map, which are on the track already: its
    /// brackets are those of any other, in the ink of the theme. That is told from whatever colour
    /// there is by a line of the ground between the two.
    pub fn paint_on_colours(&self, ui: &Ui, view: [f64; 2]) {
        let t = carbon::of(ui);
        let [a, b] = self.placed(view);
        if let Brackets::Arms(arm) = merged(self.px, b - a) {
            let off = self.px.wide(1.0);
            let wide = self.px.wide(BRACKET_W) + off;
            fill(ui.painter(), self.brackets([a, b], (arm + off).min(b - a), wide), t.background);
        }
        self.paint(ui, view, [], Color32::TRANSPARENT, t.icon_primary);
    }

    /// The window `view` in brackets of a colour, over `ground`; the marks of `steps`; and the ends
    /// of the track.
    pub fn paint(
        &self,
        ui: &Ui,
        view: [f64; 2],
        steps: impl IntoIterator<Item = f64>,
        ground: Color32,
        ink: Color32,
    ) {
        let (t, p, px) = (carbon::of(ui), ui.painter(), self.px);
        let (length, thick) = (self.length(), self.thickness());
        let [a, b] = self.placed(view);
        if ground != Color32::TRANSPARENT {
            fill(p, [self.window(view)], ground);
        }
        let line = px.wide(1.0);
        let inset = px.at(STEP_INSET);
        let steps = steps.into_iter().map(|value| {
            let x = px.at(carbon::between(self.to(value) - line / 2.0, 0.0, length - line));
            self.part([x, x + line], [inset, thick - inset])
        });
        fill(p, steps, t.border_strong_01);
        // The window's brackets merge as they near one another: their arms meet in a frame, and
        // with no room in that they are one bar. An end of the track that one of them is at, or
        // over, is told by it.
        for (x, way) in [(0.0, 1.0), (length, -1.0)] {
            if [a, b].iter().all(|w| (w - x).abs() > ARM + 2.0) {
                fill(p, self.bracket(x, way, px.wide(ARM), line), t.icon_secondary);
            }
        }
        match merged(px, b - a) {
            Brackets::Bar => fill(p, [self.window(view)], ink),
            Brackets::Arms(arm) => fill(p, self.brackets([a, b], arm, px.wide(BRACKET_W)), ink),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::{on_pixels, SCREENS};

    /// A slider somewhere on a screen, and a window on it, in pixels.
    fn each(mut look: impl FnMut(&Slider, f32, [f64; 2])) {
        for screen in SCREENS {
            for at in [10.0, 1170.18, 65.4545, 300.5] {
                for upright in [true, false] {
                    let size = if upright { [24.0, 403.3] } else { [403.3, 24.0] };
                    let track = Rect::from_min_size(Pos2::new(at, at / 3.0), size.into());
                    let slider = Slider::new(Pixels::new(screen), track, upright, [0.0, 1.0]);
                    for view in [[0.0, 1.0], [0.137, 0.4242], [0.0, 0.03], [0.9, 0.925]] {
                        look(&slider, screen, view);
                    }
                }
            }
        }
    }

    #[test]
    fn a_bracket_is_whole_on_every_screen() {
        each(|s, screen, view| {
            let px = Pixels::new(screen);
            let Brackets::Arms(arm) = merged(px, s.window(view).size()[usize::from(s.upright)])
            else {
                return;
            };
            let (track, window) = (on_pixels(s.track, screen), on_pixels(s.window(view), screen));
            let wide = px.count(BRACKET_W) as i32;
            let pieces: Vec<_> = s.brackets(s.placed(view), arm, px.wide(BRACKET_W)).collect();
            let pieces: Vec<_> = pieces.into_iter().map(|rect| on_pixels(rect, screen)).collect();
            // From side to side of the track, and from end to end of the window: not a pixel beside.
            let all = pieces
                .iter()
                .copied()
                .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
            assert_eq!(all, Some(window), "{screen}");
            let (x, y) = if s.upright { (0, 1) } else { (1, 0) };
            assert_eq!([window[x], window[x + 2]], [track[x], track[x + 2]]);
            assert!(window[y] >= track[y] && window[y + 2] <= track[y + 2]);
            for bracket in pieces.chunks(3) {
                let [back, one, other] = [bracket[0], bracket[1], bracket[2]];
                // All of it is as wide, and the arms are as long, and at both sides of the track.
                assert_eq!(back[y + 2] - back[y], wide);
                assert_eq!([one[x + 2] - one[x], other[x + 2] - other[x]], [wide; 2]);
                assert_eq!([one[y], one[y + 2]], [other[y], other[y + 2]]);
                assert_eq!([one[x], other[x + 2]], [track[x], track[x + 2]]);
                // They begin where the back of it ends.
                assert!(one[y] == back[y + 2] || one[y + 2] == back[y], "{bracket:?}");
            }
        });
    }

    #[test]
    fn everything_on_a_slider_is_on_pixels() {
        each(|s, screen, view| {
            for rect in [s.window(view), s.marked(view, true), s.marked([view[0]; 2], false)] {
                on_pixels(rect, screen);
                assert!(s.track.expand(0.01).contains_rect(rect), "{rect:?} at {screen}");
            }
        });
    }

    #[test]
    fn sliders_that_are_as_thick_are_so_on_the_screen() {
        for screen in SCREENS {
            let thick = |x: f32| {
                let track = Rect::from_min_size(Pos2::new(x, 65.4), Vec2::new(24.0, 300.0));
                let s = Slider::new(Pixels::new(screen), track, true, [0.0, 1.0]);
                let [l, t, r, b] = on_pixels(s.track, screen);
                [r - l, t, b]
            };
            let one = thick(10.0);
            assert!((0..40).all(|i| thick(10.0 + 8.13 * i as f32) == one), "{screen}");
        }
    }

    #[test]
    fn painting_a_window_does_not_move_it() {
        // What is dragged begins from where it is, and not from the pixel it is drawn on.
        each(|s, _, view| {
            let [a, b] = s.drawn(view).map(|v| s.from(v));
            assert!((a - view[0]).abs() < 1e-4 && (b - view[1]).abs() < 1e-4, "{view:?}");
        });
    }

    #[test]
    fn the_brackets_of_a_narrow_window_are_one() {
        let merged = |width: f32| merged(Pixels::new(1.0), width);
        assert_eq!(merged(200.0), Brackets::Arms(ARM));
        assert_eq!(merged(13.0), Brackets::Arms(ARM));
        // Their arms meet, in the pixel in the middle if there is one.
        for (w, arm) in [(7.0, 4.0), (8.0, 4.0), (12.0, 6.0)] {
            assert_eq!(merged(w), Brackets::Arms(arm));
        }
        assert_eq!(merged(3.0), Brackets::Bar);
    }

    #[test]
    fn one_that_stands_begins_at_the_bottom() {
        let track = Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(32.0, 120.0));
        let s = Slider::new(Pixels::new(1.0), track, true, [0.0, 50.0]);
        assert_eq!((s.at(0.0), s.at(50.0), s.at(25.0)), (120.0, 20.0, 70.0));
        assert_eq!(s.window([10.0, 20.0]).y_range(), egui::Rangef::new(80.0, 100.0));
        assert_eq!(s.window([10.0, 20.0]).x_range(), track.x_range());
        assert_eq!(s.from(s.along(Pos2::new(0.0, 70.0))), 25.0);
        let lying = Slider::new(Pixels::new(1.0), track, false, [0.0, 11.0]);
        assert_eq!((lying.at(0.0), lying.at(11.0)), (10.0, 32.0));
        assert_eq!(lying.window([1.0, 3.0]).x_range(), egui::Rangef::new(12.0, 16.0));
    }

    #[test]
    fn what_is_marked_is_on_the_track() {
        let track = Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(110.0, 42.0));
        let s = Slider::new(Pixels::new(1.0), track, false, [0.0, 50.0]);
        assert_eq!(s.marked([25.0, 25.0], false).x_range(), egui::Rangef::new(59.0, 61.0));
        assert_eq!(s.marked([10.0, 20.0], true).x_range(), egui::Rangef::new(30.0, 50.0));
        for (of, lasts) in [([0.0; 2], false), ([50.0; 2], false), ([50.0; 2], true)] {
            assert!(track.contains_rect(s.marked(of, lasts)), "{of:?}");
        }
        assert_eq!(Marked::says(["1".into(), "1".into()]).len(), 1);
    }

    #[test]
    fn a_window_of_nothing_is_seen_and_stays_on_the_track() {
        let track = Rect::from_min_max(Pos2::ZERO, Pos2::new(22.0, 100.0));
        let s = Slider::new(Pixels::new(1.0), track, true, [0.0, 1.0]);
        for at in [0.0, 0.5, 1.0] {
            let w = s.window([at, at]);
            assert!(w.height() >= LEAST / 2.0 && track.contains_rect(w), "{w:?}");
        }
    }
}
