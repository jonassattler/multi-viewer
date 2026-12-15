//! What the mouse does on a plot, as Options ▸ Controls sets it: which keys confine a gesture
//! to one direction and which one moves the plot itself, what the wheel zooms, and the dialog
//! that sets and lists all of it.
//!
//! plotcore has gestures and keys of its own: asked for `zoomModifiers` `keycaps`, Shift is y,
//! Control is x, and neither is both, for the wheel and for the band a right drag draws. A
//! figure is therefore not handed egui's events as they are but [`Controls::translate`]d: the
//! keys held here become the keys plotcore has for the same thing. What it has no gesture for
//! -- a drag along one axis, moving a plot -- is made of those it has, here and in
//! [`crate::pane`].
//!
//! The X, which the transform modifier may be, is a key like any other to egui and in no
//! event's modifiers: [`x_held`] says whether it is down.
//!
//! The list of gestures in the dialog is written by the same functions that decide them
//! ([`Controls::table`]), so that what it says is what happens.

use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, Ui};
use serde::{Deserialize, Serialize};

use crate::carbon::{self, Hint};
use crate::units::{pick_menu, ComboGeom};

/// A key held with the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Key {
    Ctrl,
    Shift,
    Alt,
    X,
}

impl Key {
    pub fn label(self) -> &'static str {
        match self {
            Key::Ctrl => "Ctrl",
            Key::Shift => "Shift",
            Key::Alt => "Alt",
            Key::X => "X",
        }
    }

    /// Whether it is held, with these modifiers and, or not, the X.
    fn held(self, m: Modifiers, x: bool) -> bool {
        match self {
            Key::Ctrl => m.ctrl || m.mac_cmd,
            Key::Shift => m.shift,
            Key::Alt => m.alt,
            Key::X => x,
        }
    }
}

/// What a modifier is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Vertical,
    Horizontal,
    Transform,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::Vertical, Role::Horizontal, Role::Transform];

    pub fn label(self) -> &'static str {
        match self {
            Role::Vertical => "Vertical Modifier",
            Role::Horizontal => "Horizontal Modifier",
            Role::Transform => "Transform Modifier",
        }
    }

    /// The keys it may have.
    pub fn keys(self) -> &'static [Key] {
        match self {
            Role::Vertical | Role::Horizontal => &[Key::Ctrl, Key::Shift, Key::Alt],
            Role::Transform => &[Key::Ctrl, Key::Shift, Key::Alt, Key::X],
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Role::Vertical => "Held, a gesture changes only the y axis",
            Role::Horizontal => {
                "Held, a gesture changes only the time axis; what it does with the wheel is in \
                 the table"
            }
            Role::Transform => {
                "Held, a gesture moves or scales the plot itself rather than the view. Some \
                 window managers take Alt and a drag for moving the window: pick another key \
                 here, X for one, if yours does."
            }
        }
    }
}

/// The axes a gesture changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axes {
    Both,
    X,
    Y,
}

impl Axes {
    pub fn x(self) -> bool {
        self != Axes::Y
    }

    pub fn y(self) -> bool {
        self != Axes::X
    }

    /// The keys plotcore takes these axes by, under its `keycaps`.
    fn keys(self) -> Modifiers {
        match self {
            Axes::Both => Modifiers::NONE,
            Axes::X => Modifiers::CTRL,
            Axes::Y => Modifiers::SHIFT,
        }
    }

    /// `to`, with what these axes do not change left as it is in `from`.
    pub fn confine(self, from: Pos2, to: Pos2) -> Pos2 {
        Pos2::new(if self.x() { to.x } else { from.x }, if self.y() { to.y } else { from.y })
    }
}

/// What Options ▸ Controls sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Controls {
    pub vertical: Key,
    pub horizontal: Key,
    pub transform: Key,
    /// The wheel the other way round, on the plots and on the timeline.
    pub reverse_scroll: bool,
    /// The wheel alone zooms both axes, and with the horizontal modifier only time; off, it
    /// is the other way round.
    pub scroll_both: bool,
}

impl Default for Controls {
    fn default() -> Controls {
        Controls {
            vertical: Key::Ctrl,
            horizontal: Key::Shift,
            transform: Key::Alt,
            reverse_scroll: false,
            scroll_both: false,
        }
    }
}

/// How much a notch of the wheel multiplies a plot's scale by.
const SCALE_NOTCH: f64 = 1.1;

impl Controls {
    pub fn key(&self, role: Role) -> Key {
        match role {
            Role::Vertical => self.vertical,
            Role::Horizontal => self.horizontal,
            Role::Transform => self.transform,
        }
    }

    fn key_mut(&mut self, role: Role) -> &mut Key {
        match role {
            Role::Vertical => &mut self.vertical,
            Role::Horizontal => &mut self.horizontal,
            Role::Transform => &mut self.transform,
        }
    }

    /// Give `role` a key. What had it gets the one `role` had, or, where that is none it may
    /// have, the one that is free: no key is ever two's.
    pub fn assign(&mut self, role: Role, key: Key) {
        let had = self.key(role);
        if let Some(other) = Role::ALL.into_iter().find(|&r| r != role && self.key(r) == key) {
            let free = |k: &Key| Role::ALL.iter().all(|&r| self.key(r) != *k);
            let keys = other.keys();
            let gets = keys.iter().find(|&&k| k == had).or_else(|| keys.iter().find(|&k| free(k)));
            *self.key_mut(other) = gets.copied().unwrap_or(had);
        }
        *self.key_mut(role) = key;
    }

    /// These, or with a key for two things, or for one that may not have it -- no menu sets
    /// that, a file edited by hand may -- the keys there are by default.
    pub fn checked(self) -> Controls {
        let [a, b, c] = Role::ALL.map(|r| self.key(r));
        let may = Role::ALL.iter().all(|r| r.keys().contains(&self.key(*r)));
        if may && a != b && b != c && a != c {
            return self;
        }
        let d = Controls::default();
        Controls { vertical: d.vertical, horizontal: d.horizontal, transform: d.transform, ..self }
    }

    /// Whether a gesture with these keys, and the X or not, is the plot's rather than the
    /// view's.
    pub fn transforms(&self, m: Modifiers, x: bool) -> bool {
        self.transform.held(m, x)
    }

    fn vertical_held(&self, m: Modifiers) -> bool {
        self.vertical.held(m, false)
    }

    fn horizontal_held(&self, m: Modifiers) -> bool {
        self.horizontal.held(m, false)
    }

    /// The axes a drag, a band or a double click changes with these keys held.
    pub fn axes(&self, m: Modifiers) -> Axes {
        match (self.vertical_held(m), self.horizontal_held(m)) {
            (true, false) => Axes::Y,
            (false, true) => Axes::X,
            _ => Axes::Both,
        }
    }

    /// The axes the wheel zooms with these keys held. Time alone is what it zooms most, so
    /// that is the wheel alone, unless `scroll_both`.
    pub fn wheel_axes(&self, m: Modifiers) -> Axes {
        match (self.vertical_held(m), self.horizontal_held(m)) {
            (true, false) => Axes::Y,
            (true, true) => Axes::Both,
            (false, horizontal) if horizontal == self.scroll_both => Axes::X,
            (false, _) => Axes::Both,
        }
    }

    /// A turn of the wheel, as Reverse Scrolling has it.
    pub fn turned(&self, notches: f32) -> f32 {
        if self.reverse_scroll {
            -notches
        } else {
            notches
        }
    }

    /// What the wheel multiplies a plot's scale by in these events; 1 when it was not turned
    /// with the transform modifier. `x` is whether the X was held.
    pub fn scaling(&self, events: &[Event], x: bool) -> f64 {
        let ours = |e: &&Event| match e {
            Event::MouseWheel { modifiers, .. } => self.transforms(*modifiers, x),
            _ => false,
        };
        let turned: f32 = events.iter().filter(ours).map(notches).sum();
        SCALE_NOTCH.powf(f64::from(self.turned(turned)))
    }

    /// A frame's events as a figure is to have them, and the keys held with them: what zooms
    /// an axis here, as plotcore has it, and what is the plot's and not the view's left out.
    /// `now` is what is held at the end of the frame, `x` whether the X was. `drag` is where the left button went
    /// down for a drag of a view, remembered from frame to frame: a drag along one axis is one
    /// that stays, on the other, where it began.
    pub fn translate(
        &self,
        events: &[Event],
        now: Modifiers,
        x: bool,
        drag: &mut Option<Pos2>,
    ) -> (Vec<Event>, Modifiers) {
        let mut out = Vec::with_capacity(events.len());
        for event in events {
            let mut event = event.clone();
            match &mut event {
                Event::PointerMoved(p) => {
                    if let Some(from) = *drag {
                        *p = self.axes(now).confine(from, *p);
                    }
                }
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers,
                } => {
                    if *pressed {
                        *drag = (!self.transforms(*modifiers, x)).then_some(*pos);
                        if drag.is_none() {
                            continue;
                        }
                    } else if let Some(from) = drag.take() {
                        *pos = self.axes(*modifiers).confine(from, *pos);
                    }
                    *modifiers = Modifiers::NONE;
                }
                Event::PointerButton { modifiers, .. } => *modifiers = self.axes(*modifiers).keys(),
                Event::MouseWheel { delta, modifiers, .. } => {
                    if self.transforms(*modifiers, x) {
                        continue;
                    }
                    if self.reverse_scroll {
                        *delta = -*delta;
                    }
                    *modifiers = self.wheel_axes(*modifiers).keys();
                }
                _ => {}
            }
            out.push(event);
        }
        (out, self.axes(now).keys())
    }

    /// Every gesture and what it does, as the dialog lists them: those of the view, then
    /// those of a plot.
    pub fn table(&self) -> [Vec<(String, &'static str)>; 2] {
        use Role::{Horizontal, Transform, Vertical};
        // The keys of some roles, held at once.
        let held = |roles: &[Role]| {
            roles.iter().fold(Modifiers::NONE, |m, &r| {
                m | match self.key(r) {
                    Key::Ctrl => Modifiers::CTRL,
                    Key::Shift => Modifiers::SHIFT,
                    Key::Alt => Modifiers::ALT,
                    // Only what moves a plot is asked for by it, and that is no axis.
                    Key::X => Modifiers::NONE,
                }
            })
        };
        let name = |roles: &[Role], mouse: &str| {
            let keys = roles.iter().map(|&r| self.key(r).label());
            keys.chain([mouse]).collect::<Vec<_>>().join(" + ")
        };
        let pick = |axes: Axes, says: [&'static str; 3]| match axes {
            Axes::Both => says[0],
            Axes::Y => says[1],
            Axes::X => says[2],
        };
        let mut view = Vec::new();
        for (mouse, says) in [
            (
                "Left Mouse",
                [
                    "Drag View",
                    "Drag View only in Vertical Direction",
                    "Drag View only in Horizontal Direction",
                ],
            ),
            (
                "Scrollwheel",
                [
                    "Zoom View",
                    "Zoom View only in Vertical Direction",
                    "Zoom View only in Horizontal Direction",
                ],
            ),
            (
                "Right Mouse",
                [
                    "Select Zoom Region",
                    "Select Zoom Region only in Vertical Direction",
                    "Select Zoom Region only in Horizontal Direction",
                ],
            ),
            (
                "Double Click Left Mouse",
                [
                    "Reset Plot",
                    "Reset Plot only in Vertical Direction",
                    "Reset Plot only in Horizontal Direction",
                ],
            ),
        ] {
            for roles in [&[][..], &[Vertical], &[Horizontal]] {
                let m = held(roles);
                let axes = if mouse == "Scrollwheel" { self.wheel_axes(m) } else { self.axes(m) };
                view.push((name(roles, mouse), pick(axes, says)));
            }
        }
        let drag = [
            "Drag Plot, changing Shift and Offset",
            "Drag Plot, changing only Offset",
            "Drag Plot, changing only Shift",
        ];
        let moves =
            |roles: &[Role]| (name(roles, "Left Mouse"), pick(self.axes(held(roles)), drag));
        let plot = vec![
            moves(&[Transform]),
            (name(&[Transform], "Scrollwheel"), "Change Scale of Plot"),
            moves(&[Vertical, Transform]),
            moves(&[Horizontal, Transform]),
        ];
        [view, plot]
    }
}

/// How many notches a wheel event turns, up positive; 0 for any other event.
pub fn notches(event: &Event) -> f32 {
    let Event::MouseWheel { unit, delta, .. } = event else { return 0.0 };
    // Shift turns a vertical wheel horizontal on some platforms.
    let d = if delta.y != 0.0 { delta.y } else { delta.x };
    match unit {
        MouseWheelUnit::Point => d / 50.0,
        MouseWheelUnit::Line => d,
        MouseWheelUnit::Page => d * 3.0,
    }
}

/// Tell egui that the X is down where it was pressed with Ctrl: that is a cut to a window,
/// which says so in place of a key pressed, though it says the key was let go of. To be
/// called before anything asks for it in a frame.
pub fn hear_x(ctx: &egui::Context) {
    ctx.input_mut(|i| {
        // A key for cutting, and Shift and Delete, are a cut too, and no X.
        if !i.modifiers.command {
            return;
        }
        let of_x = |e: &&Event| matches!(e, Event::Cut | Event::Key { key: egui::Key::X, .. });
        if i.events.iter().rev().find(of_x) == Some(&Event::Cut) {
            i.keys_down.insert(egui::Key::X);
        }
    });
}

/// Whether the X is held, or was until this frame. Where text is being written it is a letter
/// of that, and is not.
pub fn x_held(ctx: &egui::Context) -> bool {
    !ctx.text_edit_focused()
        && ctx.input(|i| i.key_down(egui::Key::X) || i.key_released(egui::Key::X))
}

// --- the dialog ---------------------------------------------------------------------------

/// Where the dialog drew its widgets last frame, and what its table said, for the self-test.
#[derive(Clone, Debug)]
pub struct Geom {
    pub rect: Rect,
    pub discard: Rect,
    pub apply: Rect,
    /// The dropdown of each of [`Role::ALL`].
    pub keys: Vec<ComboGeom>,
    pub reverse: Rect,
    pub both: Rect,
    pub table: Vec<(String, &'static str)>,
}

impl Default for Geom {
    fn default() -> Geom {
        let none = Rect::NOTHING;
        let (keys, table) = (Vec::new(), Vec::new());
        Geom { rect: none, discard: none, apply: none, keys, reverse: none, both: none, table }
    }
}

const MODAL_W: f32 = 720.0;
/// Carbon's extra small row, and how wide the gestures are beside what they do.
const ROW_H: f32 = 24.0;
const GESTURE_W: f32 = 280.0;
const KEY_W: f32 = 80.0;
/// Between the gestures of the view and those of a plot.
const PART_GAP: f32 = 12.0;
/// What of the dialog is not its table: in a window too short for both, the table scrolls.
const AROUND: f32 = 300.0;

/// Options ▸ Controls: a dialog over everything else. `draft` is what is picked in it, which
/// Apply takes over and Discard, or Escape, throws away.
///
/// Some(true) when it is to be applied, Some(false) when it is to be discarded, and None
/// while it is open.
pub fn window(ctx: &egui::Context, draft: &mut Controls, geom: &mut Geom) -> Option<bool> {
    let mut answer = None;
    let modal = carbon::modal(ctx, "controls", MODAL_W, |ui| {
        carbon::modal_body(ui, "Controls", |ui| {
            ui.add_space(8.0);
            keys(ui, draft, geom);
            ui.add_space(8.0);
            let most = (ui.ctx().content_rect().height() - AROUND).max(4.0 * ROW_H);
            ui.scope(|ui| {
                // The scroll bar has the fill of a field, which a dialog has in its own ground.
                let t = carbon::of(ui);
                let w = &mut ui.visuals_mut().widgets;
                w.inactive.bg_fill = t.border_strong_01;
                (w.hovered.bg_fill, w.active.bg_fill) = (t.icon_secondary, t.icon_secondary);
                egui::ScrollArea::vertical().max_height(most).show(ui, |ui| table(ui, draft, geom));
            });
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let reverse = carbon::checkbox(ui, &mut draft.reverse_scroll, "Reverse Scrolling");
            geom.reverse = reverse.rect;
            reverse.hint("Turns the wheel the other way round, on the plots and on the timeline");
            let both =
                carbon::checkbox(ui, &mut draft.scroll_both, "Scrollwheel also scrolls Vertical");
            geom.both = both.rect;
            both.hint(format!(
                "The wheel alone zooms both directions, and {} with it only the horizontal one. \
                 Off, it is the other way round.",
                draft.horizontal.label()
            ));
        });
        let [discard, apply] = carbon::modal_buttons(ui, MODAL_W, "Discard", "Apply");
        if discard.clicked() {
            answer = Some(false);
        }
        if apply.clicked() {
            answer = Some(true);
        }
        (geom.discard, geom.apply) = (discard.rect, apply.rect);
    });
    // Escape while one of its lists is open closes that list, not the dialog.
    if answer.is_none()
        && modal.is_top_modal
        && !modal.any_popup_open
        && ctx.input(|i| i.key_pressed(egui::Key::Escape))
    {
        answer = Some(false);
    }
    geom.rect = modal.response.rect;
    answer
}

/// The key of each role, side by side.
fn keys(ui: &mut Ui, draft: &mut Controls, geom: &mut Geom) {
    ui.columns(Role::ALL.len(), |columns| {
        for (ui, role) in columns.iter_mut().zip(Role::ALL) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(egui::Label::new(role.label()).extend()).hint(role.hint());
                let mut key = draft.key(role);
                let choices: Vec<_> =
                    role.keys().iter().map(|&k| (k, k.label().to_owned())).collect();
                let mut at = ComboGeom { id: None, button: Rect::NOTHING, items: Vec::new() };
                pick_menu(ui, role.label(), &mut key, &choices, KEY_W, Some(&mut at));
                geom.keys.push(at);
                if key != draft.key(role) {
                    draft.assign(role, key);
                }
            });
        }
    });
}

/// The gestures and what they do, as `draft` has them: a Carbon structured list for those of
/// the view and one for those of a plot, a strong line above and below each.
fn table(ui: &mut Ui, draft: &Controls, geom: &mut Geom) {
    let t = carbon::of(ui);
    ui.spacing_mut().item_spacing.y = 0.0;
    let width = ui.available_width();
    let parts = draft.table();
    for (n, rows) in parts.iter().enumerate() {
        if n > 0 {
            ui.add_space(PART_GAP);
        }
        for (k, (gesture, does)) in rows.iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ROW_H), egui::Sense::hover());
            let strong = egui::Stroke::new(1.0, t.border_strong_01);
            let subtle = egui::Stroke::new(1.0, t.border_subtle_01);
            ui.painter().hline(
                rect.x_range(),
                rect.top() + 0.5,
                if k == 0 { strong } else { subtle },
            );
            if k + 1 == rows.len() {
                ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, strong);
            }
            let cells = [
                (rect.left() + 8.0, gesture.as_str(), t.text_primary),
                (rect.left() + GESTURE_W, does, t.text_secondary),
            ];
            for (x, text, ink) in cells {
                let cell = Rect::from_min_max(Pos2::new(x, rect.top()), rect.max);
                let layout = egui::Layout::left_to_right(egui::Align::Center);
                let mut cell = ui.new_child(
                    egui::UiBuilder::new().id_salt((n, k, text)).max_rect(cell).layout(layout),
                );
                cell.add(egui::Label::new(egui::RichText::new(text).color(ink)).extend());
            }
        }
    }
    geom.table = parts.into_iter().flatten().collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: Modifiers = Modifiers::CTRL;
    const H: Modifiers = Modifiers::SHIFT;
    const T: Modifiers = Modifiers::ALT;

    fn wheel(y: f32, modifiers: Modifiers) -> Event {
        Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: egui::vec2(0.0, y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        }
    }

    fn press(pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) -> Event {
        Event::PointerButton { pos, button, pressed, modifiers }
    }

    #[test]
    fn the_keys_choose_the_axes() {
        let c = Controls::default();
        for (keys, axes, wheel, wheel_both) in [
            (Modifiers::NONE, Axes::Both, Axes::X, Axes::Both),
            (V, Axes::Y, Axes::Y, Axes::Y),
            (H, Axes::X, Axes::Both, Axes::X),
            (V | H, Axes::Both, Axes::Both, Axes::Both),
        ] {
            assert_eq!(c.axes(keys), axes, "{keys:?}");
            assert_eq!(c.wheel_axes(keys), wheel, "{keys:?}");
            let c = Controls { scroll_both: true, ..c };
            assert_eq!(c.wheel_axes(keys), wheel_both, "{keys:?}, scroll_both");
        }
    }

    #[test]
    fn a_key_is_never_two_s() {
        let mut c = Controls::default();
        c.assign(Role::Vertical, Key::Shift);
        assert_eq!((c.vertical, c.horizontal, c.transform), (Key::Shift, Key::Ctrl, Key::Alt));
        c.assign(Role::Transform, Key::Shift);
        assert_eq!((c.vertical, c.horizontal, c.transform), (Key::Alt, Key::Ctrl, Key::Shift));
        c.assign(Role::Transform, Key::Shift);
        assert_eq!((c.vertical, c.horizontal, c.transform), (Key::Alt, Key::Ctrl, Key::Shift));
        assert_eq!(c.checked(), c);
        // As only a file edited by hand has it: the keys go back, the rest stays.
        let twice = Controls { horizontal: Key::Alt, reverse_scroll: true, ..c };
        assert_eq!(twice.checked(), Controls { reverse_scroll: true, ..Controls::default() });
    }

    #[test]
    fn the_x_is_only_for_transforming() {
        let mut c = Controls::default();
        c.assign(Role::Transform, Key::X);
        assert_eq!((c.vertical, c.horizontal, c.transform), (Key::Ctrl, Key::Shift, Key::X));
        assert_eq!(c.checked(), c);
        assert!(c.transforms(Modifiers::NONE, true) && !c.transforms(T, false));
        assert!(!Controls::default().transforms(Modifiers::NONE, true));
        // The others may have the Alt it left, and swap among themselves.
        c.assign(Role::Vertical, Key::Alt);
        assert_eq!((c.vertical, c.horizontal, c.transform), (Key::Alt, Key::Shift, Key::X));
        c.assign(Role::Vertical, Key::Shift);
        assert_eq!((c.vertical, c.horizontal, c.transform), (Key::Shift, Key::Alt, Key::X));
        // Giving it up for one of theirs does not leave them the X, but what is free.
        c.assign(Role::Transform, Key::Alt);
        assert_eq!((c.vertical, c.horizontal, c.transform), (Key::Shift, Key::Ctrl, Key::Alt));
        let wrong = Controls { vertical: Key::X, ..Controls::default() };
        assert_eq!(wrong.checked(), Controls::default());
        // The table names it, and means the same by it.
        let mut c = Controls::default();
        let was = c.table();
        c.assign(Role::Transform, Key::X);
        let [view, plot] = c.table();
        assert_eq!(view, was[0]);
        let plots: Vec<&str> = plot.iter().map(|(g, _)| g.as_str()).collect();
        assert_eq!(
            plots,
            [
                "X + Left Mouse",
                "X + Scrollwheel",
                "Ctrl + X + Left Mouse",
                "Shift + X + Left Mouse"
            ]
        );
        assert!(plot.iter().zip(&was[1]).all(|((_, now), (_, was))| now == was));
    }

    #[test]
    fn the_x_is_heard_with_ctrl_and_not_where_text_is_written() {
        let ctx = egui::Context::default();
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let x = |pressed| Event::Key {
            key: egui::Key::X,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let mut text = String::new();
        let mut frame = |events: Vec<Event>, write: bool| {
            let mut held = false;
            let input = egui::RawInput { events, ..Default::default() };
            ctx.run_ui(input, |ui| {
                hear_x(ui.ctx());
                held = x_held(ui.ctx());
                let field = ui.text_edit_singleline(&mut text);
                if write {
                    field.request_focus();
                } else {
                    field.surrender_focus();
                }
            })
            .drop_without_applying_deltas();
            held
        };
        let keys = Event::ModifiersChanged;
        assert!(!frame(vec![], false));
        assert!(frame(vec![x(true)], false));
        assert!(frame(vec![], false), "held, though nothing says so again");
        assert!(frame(vec![x(false)], false), "until this frame");
        assert!(!frame(vec![], false));
        // With Ctrl there is a cut, and no key.
        assert!(frame(vec![keys(ctrl), Event::Cut], false));
        assert!(frame(vec![], false));
        assert!(frame(vec![x(false)], false));
        assert!(!frame(vec![], false));
        frame(vec![Event::Cut, x(false)], false);
        assert!(!frame(vec![], false), "pressed and let go of in one frame");
        // Shift and Delete is a cut on Windows, and not this key.
        assert!(!frame(vec![keys(Modifiers::SHIFT), Event::Cut], false));
        frame(vec![keys(Modifiers::NONE)], true);
        assert!(!frame(vec![x(true)], true), "a letter of a text");
    }

    #[test]
    fn the_table_says_what_controls_md_does() {
        let want = "\
Left Mouse | Drag View
Ctrl + Left Mouse | Drag View only in Vertical Direction
Shift + Left Mouse | Drag View only in Horizontal Direction
Scrollwheel | Zoom View only in Horizontal Direction
Ctrl + Scrollwheel | Zoom View only in Vertical Direction
Shift + Scrollwheel | Zoom View
Right Mouse | Select Zoom Region
Ctrl + Right Mouse | Select Zoom Region only in Vertical Direction
Shift + Right Mouse | Select Zoom Region only in Horizontal Direction
Double Click Left Mouse | Reset Plot
Ctrl + Double Click Left Mouse | Reset Plot only in Vertical Direction
Shift + Double Click Left Mouse | Reset Plot only in Horizontal Direction
Alt + Left Mouse | Drag Plot, changing Shift and Offset
Alt + Scrollwheel | Change Scale of Plot
Ctrl + Alt + Left Mouse | Drag Plot, changing only Offset
Shift + Alt + Left Mouse | Drag Plot, changing only Shift";
        let text = |c: &Controls| -> Vec<String> {
            c.table().iter().flatten().map(|(g, d)| format!("{g} | {d}")).collect()
        };
        let mut c = Controls::default();
        assert_eq!(text(&c).join("\n"), want);
        // The box under the table changes what the table says of the wheel, and nothing else.
        c.scroll_both = true;
        let now = text(&c);
        assert_eq!(now[3], "Scrollwheel | Zoom View");
        assert_eq!(now[4], "Ctrl + Scrollwheel | Zoom View only in Vertical Direction");
        assert_eq!(now[5], "Shift + Scrollwheel | Zoom View only in Horizontal Direction");
        let rest = |t: &[String]| [&t[..3], &t[6..]].concat();
        assert_eq!(rest(&now), rest(&want.lines().map(str::to_owned).collect::<Vec<_>>()));
        // ...and a key that changes hands is named where it went.
        c.assign(Role::Vertical, Key::Alt);
        assert_eq!(text(&c)[1], "Alt + Left Mouse | Drag View only in Vertical Direction");
        assert_eq!(text(&c)[12], "Ctrl + Left Mouse | Drag Plot, changing Shift and Offset");
    }

    #[test]
    fn plotcore_is_given_the_keys_it_has_for_an_axis() {
        let c = Controls { reverse_scroll: true, ..Controls::default() };
        let at = Pos2::new(50.0, 60.0);
        let right = |m| press(at, PointerButton::Secondary, true, m);
        let events =
            [wheel(1.0, Modifiers::NONE), wheel(1.0, V), wheel(1.0, H), right(V), right(H)];
        let (out, now) = c.translate(&events, V, false, &mut None);
        // Control is x to plotcore and Shift is y; reversed, the wheel turns the other way.
        assert_eq!(
            out,
            [
                wheel(-1.0, Modifiers::CTRL),
                wheel(-1.0, Modifiers::SHIFT),
                wheel(-1.0, Modifiers::NONE),
                right(Modifiers::SHIFT),
                right(Modifiers::CTRL),
            ]
        );
        assert_eq!(now, Modifiers::SHIFT);
    }

    #[test]
    fn a_drag_along_one_axis_stays_where_it_began_on_the_other() {
        let c = Controls::default();
        let (from, to) = (Pos2::new(50.0, 60.0), Pos2::new(90.0, 75.0));
        let left = |pos, pressed, m| press(pos, PointerButton::Primary, pressed, m);
        let mut drag = None;
        c.translate(&[left(from, true, V)], V, false, &mut drag);
        assert_eq!(drag, Some(from));
        let (out, _) = c.translate(&[Event::PointerMoved(to)], V, false, &mut drag);
        assert_eq!(out, [Event::PointerMoved(Pos2::new(50.0, 75.0))]);
        // The key let go of, or the other one taken, is as if it had been so all along.
        let (out, _) = c.translate(&[Event::PointerMoved(to)], H, false, &mut drag);
        assert_eq!(out, [Event::PointerMoved(Pos2::new(90.0, 60.0))]);
        let (out, _) = c.translate(&[left(to, false, Modifiers::NONE)], H, false, &mut drag);
        assert_eq!(out, [left(to, false, Modifiers::NONE)]);
        assert_eq!(drag, None);
        let (out, _) = c.translate(&[Event::PointerMoved(to)], V, false, &mut drag);
        assert_eq!(out, [Event::PointerMoved(to)], "no drag, nothing confined");
    }

    #[test]
    fn what_moves_a_plot_does_not_reach_plotcore() {
        let c = Controls::default();
        let at = Pos2::new(50.0, 60.0);
        let events = [press(at, PointerButton::Primary, true, T), wheel(2.0, T), wheel(1.0, T | V)];
        let mut drag = None;
        let (out, _) = c.translate(&events, T, false, &mut drag);
        assert_eq!((out, drag), (vec![], None));
        assert!((c.scaling(&events, false) - 1.1f64.powi(3)).abs() < 1e-12);
        let c = Controls { reverse_scroll: true, ..c };
        assert!((c.scaling(&events, false) - 1.1f64.powi(-3)).abs() < 1e-12);
        assert_eq!(c.scaling(&[wheel(2.0, V)], false), 1.0);
        // The X is in no event: it is said beside them.
        let c = Controls { transform: Key::X, ..Controls::default() };
        let left = |m| press(at, PointerButton::Primary, true, m);
        let events = [left(Modifiers::NONE), wheel(1.0, Modifiers::NONE)];
        assert_eq!(c.translate(&events, V, true, &mut drag).0, []);
        assert_eq!((drag, c.scaling(&events, true)), (None, 1.1));
        assert_eq!(c.translate(&events, V, false, &mut drag).0.len(), 2);
        assert_eq!((drag, c.scaling(&events, false)), (Some(at), 1.0));
    }
}
