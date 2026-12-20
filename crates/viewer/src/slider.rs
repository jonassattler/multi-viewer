//! A range slider: a track that is the whole of something, its ends in brackets, and on it, in
//! brackets of a colour, the window of it that is shown, to be moved and resized. The timeline
//! under the plots is one, lying; how far along a path that window is is one standing up, its
//! beginning at the bottom.
//!
//! Where something is on a track is counted in points from its beginning, whichever way the
//! track runs: only [`Slider::point`] knows which way that is.

use egui::{Color32, CornerRadius, CursorIcon, Id, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

use crate::carbon;
use crate::controls::{self, Controls};

/// The arms of the brackets.
const ARM: f32 = 5.0;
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
fn merged(width: f32) -> Brackets {
    // Two uprights of 2 px, and as much between them as tells them apart.
    if width < 2.0 + 2.0 + 3.0 {
        Brackets::Bar
    } else if width < 2.0 * ARM + 3.0 {
        Brackets::Arms(width / 2.0)
    } else {
        Brackets::Arms(ARM)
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
    pub track: Rect,
    /// It stands, its beginning at the bottom.
    pub upright: bool,
    /// What it begins and ends at.
    pub whole: [f64; 2],
}

impl Slider {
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

    /// A window as it is drawn: where it begins and ends on the track.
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

    /// The rectangle of a window on the track.
    pub fn window(&self, window: [f64; 2]) -> Rect {
        let [a, b] = self.drawn(window);
        Rect::from_two_pos(self.point(a, 0.0), self.point(b, self.thickness()))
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
        let cursor = match pointer.and_then(near) {
            Some(Grab::Start | Grab::End) if self.upright => CursorIcon::ResizeVertical,
            Some(Grab::Start | Grab::End) => CursorIcon::ResizeHorizontal,
            Some(Grab::Window) => CursorIcon::Grab,
            None => CursorIcon::PointingHand,
        };
        (response.on_hover_cursor(cursor), moved)
    }

    /// Where something is that is marked: a line across the track, or all there is between two
    /// places, if it goes from one to the other.
    pub fn marked(&self, [a, b]: [f64; 2], lasts: bool) -> Rect {
        let half = if lasts { 0.0 } else { MARK_W / 2.0 };
        let end = self.length();
        let [from, to] = match lasts {
            true => self.drawn([a, b]),
            false => [self.to(a).clamp(half, (end - half).max(half)); 2],
        };
        Rect::from_two_pos(self.point(from - half, 0.0), self.point(to + half, self.thickness()))
    }

    /// Paint that, over everything else on it.
    pub fn paint_mark(&self, ui: &Ui, rect: Rect, ink: Color32) {
        let (p, t) = (ui.painter(), carbon::of(ui));
        let (along, across) =
            if self.upright { (Vec2::Y, rect.height()) } else { (Vec2::X, rect.width()) };
        // Off what is beside it, which may be of the same colour.
        p.rect_filled(rect.expand2(along), CornerRadius::ZERO, t.field_01);
        if across <= 2.0 * MARK_W {
            p.rect_filled(rect, CornerRadius::ZERO, ink);
            return;
        }
        p.rect_filled(rect, CornerRadius::ZERO, ink.gamma_multiply(0.45));
        for end in [rect.min, rect.max - along * MARK_W] {
            let size = if self.upright {
                Vec2::new(rect.width(), MARK_W)
            } else {
                Vec2::new(MARK_W, rect.height())
            };
            let at = if self.upright {
                Pos2::new(rect.left(), end.y)
            } else {
                Pos2::new(end.x, rect.top())
            };
            p.rect_filled(Rect::from_min_size(at, size), CornerRadius::ZERO, ink);
        }
    }

    /// The track itself, under everything on it.
    pub fn paint_ground(&self, ui: &Ui) {
        ui.painter().rect_filled(self.track, CornerRadius::ZERO, carbon::of(ui).field_01);
    }

    /// The window `view` in `colour`, over a ground of `fill`; the marks of `steps`; and the ends
    /// of the track.
    pub fn paint(
        &self,
        ui: &Ui,
        view: [f64; 2],
        steps: impl IntoIterator<Item = f64>,
        fill: Color32,
        colour: Color32,
    ) {
        let t = carbon::of(ui);
        let p = ui.painter();
        let (length, thick) = (self.length(), self.thickness());
        let [a, b] = self.drawn(view);
        p.rect_filled(self.window(view), CornerRadius::ZERO, fill);
        for value in steps {
            let x = self.to(value).clamp(0.5, length - 0.5);
            let line = [self.point(x, STEP_INSET), self.point(x, thick - STEP_INSET)];
            p.line_segment(line, Stroke::new(1.0, t.border_strong_01));
        }
        // A bracket at `x`, opening to the end with `way` 1 and to the beginning with -1, its
        // arms `arm` long.
        let bracket = |x: f32, way: f32, arm: f32, stroke: Stroke| {
            let half = stroke.width / 2.0;
            let x0 = x + way * half;
            p.line_segment([self.point(x0, 0.0), self.point(x0, thick)], stroke);
            for across in [half, thick - half] {
                p.line_segment([self.point(x, across), self.point(x + way * arm, across)], stroke);
            }
        };
        // The window's brackets merge as they near one another: their arms meet in a frame, and
        // with no room in that they are one bar. An end of the track that one of them is at, or
        // over, is told by it.
        let rest = Stroke::new(1.0, t.icon_secondary);
        for (x, way) in [(0.0, 1.0), (length, -1.0)] {
            if [a, b].iter().all(|w| (w - x).abs() > ARM + 2.0) {
                bracket(x, way, ARM, rest);
            }
        }
        match merged(b - a) {
            Brackets::Bar => {
                p.rect_filled(self.window(view), CornerRadius::ZERO, colour);
            }
            Brackets::Arms(arm) => {
                let stroke = Stroke::new(2.0, colour);
                bracket(a, 1.0, arm, stroke);
                bracket(b, -1.0, arm, stroke);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_brackets_of_a_narrow_window_are_one() {
        assert_eq!(merged(200.0), Brackets::Arms(ARM));
        assert_eq!(merged(13.0), Brackets::Arms(ARM));
        // Their arms meet, and never cross.
        for w in [7.0, 9.0, 12.9] {
            assert_eq!(merged(w), Brackets::Arms(w / 2.0));
        }
        assert_eq!(merged(3.0), Brackets::Bar);
    }

    #[test]
    fn one_that_stands_begins_at_the_bottom() {
        let track = Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(32.0, 120.0));
        let s = Slider { track, upright: true, whole: [0.0, 50.0] };
        assert_eq!((s.at(0.0), s.at(50.0), s.at(25.0)), (120.0, 20.0, 70.0));
        assert_eq!(s.window([10.0, 20.0]).y_range(), egui::Rangef::new(80.0, 100.0));
        assert_eq!(s.window([10.0, 20.0]).x_range(), track.x_range());
        assert_eq!(s.from(s.along(Pos2::new(0.0, 70.0))), 25.0);
        let lying = Slider { track, upright: false, whole: [0.0, 11.0] };
        assert_eq!((lying.at(0.0), lying.at(11.0)), (10.0, 32.0));
        assert_eq!(lying.window([1.0, 3.0]).x_range(), egui::Rangef::new(12.0, 16.0));
    }

    #[test]
    fn what_is_marked_is_on_the_track() {
        let track = Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(110.0, 42.0));
        let s = Slider { track, upright: false, whole: [0.0, 50.0] };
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
        let s = Slider { track, upright: true, whole: [0.0, 1.0] };
        for at in [0.0, 0.5, 1.0] {
            let w = s.window([at, at]);
            assert!(w.height() >= LEAST / 2.0 && track.contains_rect(w), "{w:?}");
        }
    }
}
