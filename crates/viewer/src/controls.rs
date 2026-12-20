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

/// How high a band that is so wide has to be not to be flat, and how wide one that is so high not to
/// be narrow: a part of the other side, and at the most what anybody sees as the side of a box.
fn not_flat(wide: f32) -> f32 {
    (wide * 0.6).clamp(8.0, 20.0)
}

fn not_narrow(high: f32) -> f32 {
    (high * 0.6).min(20.0)
}

/// What a band drawn between two places selects, as plotly has it: one that is hardly high is
/// meant to be of a time, and takes all of y, and one that is hardly wide all of x.
fn boxed(from: Pos2, to: Pos2) -> Axes {
    let (wide, high) = ((to.x - from.x).abs(), (to.y - from.y).abs());
    if high < not_flat(wide) {
        Axes::X
    } else if wide < not_narrow(high) {
        Axes::Y
    } else {
        Axes::Both
    }
}

/// Where the buttons went down for the drags that are under way, from frame to frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pressed {
    /// The left one, for a drag of a view.
    pub view: Option<Pos2>,
    /// The right one, for a band, and where that has come to.
    pub band: Option<[Pos2; 2]>,
}

/// Which sample of a plot the cursor is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Snap {
    /// The one drawn nearest to the pointer.
    #[default]
    Nearest,
    /// The one nearest in time to where the pointer is, however far over or under it.
    Time,
}

impl Snap {
    pub const ALL: [Snap; 2] = [Snap::Nearest, Snap::Time];

    pub fn label(self) -> &'static str {
        match self {
            Snap::Nearest => "Cursor Snaps to Nearest",
            Snap::Time => "Cursor Snaps to Time",
        }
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
    /// A zoom region that is hardly high is of all of y, and one that is hardly wide of all of x.
    pub box_zoom: bool,
    /// Which sample the cursor of the plot under the pointer is on.
    pub snap: Snap,
    /// Held, the wheel turns the map of the Earth: one of [`ROTATE_KEYS`].
    pub rotate: Key,
}

/// The keys the wheel may turn the map with.
pub const ROTATE_KEYS: [Key; 2] = [Key::Shift, Key::Ctrl];

impl Default for Controls {
    fn default() -> Controls {
        Controls {
            vertical: Key::Ctrl,
            horizontal: Key::Shift,
            transform: Key::Alt,
            reverse_scroll: false,
            scroll_both: false,
            box_zoom: true,
            snap: Snap::default(),
            rotate: Key::Shift,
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
    pub fn checked(mut self) -> Controls {
        if !ROTATE_KEYS.contains(&self.rotate) {
            self.rotate = Controls::default().rotate;
        }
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

    /// Whether the wheel turns the map with these keys held.
    pub fn rotates(&self, m: Modifiers) -> bool {
        self.rotate.held(m, false)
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

    /// The axes a band between two places zooms with these keys held: those the keys say, or
    /// without any what it looks like.
    fn band_axes(&self, m: Modifiers, [from, to]: [Pos2; 2]) -> Axes {
        match self.axes(m) {
            Axes::Both if self.box_zoom && !self.vertical_held(m) => boxed(from, to),
            axes => axes,
        }
    }

    /// What says on a band, which is drawn as `region`, how it was understood, and how far the
    /// pointer has to go for it to be another, as plotly does it: a line each. One that is of a time
    /// is between brackets at its ends, and is for as long as the pointer is no higher or lower than
    /// they are; one that is of values is between such that lie. A box has its corners marked.
    /// Nothing where it is the keys that say what it is, or where it is too small to be one.
    pub fn band_marks(&self, m: Modifiers, band: [Pos2; 2], region: Rect) -> Vec<Vec<Pos2>> {
        /// The arms of the brackets, and what plotcore takes for no band.
        const ARM: f32 = 5.0;
        const SLIP: f32 = 12.0;
        if !self.box_zoom || self.axes(m) != Axes::Both || self.vertical_held(m) {
            return Vec::new();
        }
        let [from, to] = band;
        let (wide, high) = ((to.x - from.x).abs(), (to.y - from.y).abs());
        let of = |points: &[[f32; 2]]| points.iter().map(|&[x, y]| Pos2::new(x, y)).collect();
        let (l, r, t, b) = (region.left(), region.right(), region.top(), region.bottom());
        match boxed(from, to) {
            Axes::X if wide >= SLIP => {
                let (up, down) = (from.y - not_flat(wide), from.y + not_flat(wide));
                let ends = [(l, ARM), (r, -ARM)];
                ends.map(|(x, arm)| of(&[[x + arm, up], [x, up], [x, down], [x + arm, down]]))
                    .to_vec()
            }
            Axes::Y if high >= SLIP => {
                let (left, right) = (from.x - not_narrow(high), from.x + not_narrow(high));
                let ends = [(t, ARM), (b, -ARM)];
                ends.map(|(y, arm)| of(&[[left, y + arm], [left, y], [right, y], [right, y + arm]]))
                    .to_vec()
            }
            Axes::Both if wide.min(high) >= SLIP => {
                // As long as they can be and still be apart.
                let long = (wide.min(high) / 2.0 - 2.0).min(10.0);
                let corners = [(l, long, t, long), (r, -long, t, long)];
                let corners =
                    corners.into_iter().chain([(l, long, b, -long), (r, -long, b, -long)]);
                corners.map(|(x, dx, y, dy)| of(&[[x + dx, y], [x, y], [x, y + dy]])).collect()
            }
            _ => Vec::new(),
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
    /// `now` is what is held at the end of the frame, `x` whether the X was. `at` is where the
    /// buttons went down, remembered from frame to frame: a drag along one axis is one that stays,
    /// on the other, where it began, and what a band is of goes by how it looks.
    pub fn translate(
        &self,
        events: &[Event],
        now: Modifiers,
        x: bool,
        at: &mut Pressed,
    ) -> (Vec<Event>, Modifiers) {
        let drag = &mut at.view;
        let mut out = Vec::with_capacity(events.len());
        for event in events {
            let mut event = event.clone();
            match &mut event {
                Event::PointerMoved(p) => {
                    if let Some([_, to]) = &mut at.band {
                        *to = *p;
                    }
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
                Event::PointerButton {
                    pos,
                    button: PointerButton::Secondary,
                    pressed,
                    modifiers,
                } => {
                    let band = if *pressed { Some([*pos; 2]) } else { at.band.take() };
                    let axes = match band.filter(|_| !*pressed) {
                        Some([from, _]) => self.band_axes(*modifiers, [from, *pos]),
                        None => self.axes(*modifiers),
                    };
                    if *pressed {
                        at.band = band;
                    }
                    *modifiers = axes.keys();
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
        // plotcore draws a band by the keys held now, whatever else they are for.
        let axes = at.band.map_or(self.axes(now), |band| self.band_axes(now, band));
        (out, axes.keys())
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
                    "Fit Points in View only in Vertical Direction",
                    "Fit Points in View only in Horizontal Direction",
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

    /// Every gesture on a map and what it does, likewise.
    pub fn map_table(&self) -> Vec<(String, &'static str)> {
        let with = |key: Key, mouse: &str| format!("{} + {mouse}", key.label());
        let mut out = Vec::new();
        for (mouse, says) in [
            (
                "Left Mouse",
                [
                    "Drag Map",
                    "Drag Map only in Vertical Direction",
                    "Drag Map only in Horizontal Direction",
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
        ] {
            out.push((mouse.to_owned(), says[0]));
            out.push((with(self.vertical, mouse), says[1]));
            out.push((with(self.horizontal, mouse), says[2]));
        }
        let wheel = "Scrollwheel";
        out.insert(3, (wheel.to_owned(), "Zoom Map"));
        out.insert(4, (with(self.rotate, wheel), "Rotate Map around the Cursor, not on X/Y"));
        let rose = format!("{wheel} on the Wind Rose");
        out.insert(5, (rose, "Rotate Map around its Center, not on X/Y"));
        out.push(("Double Click Left Mouse".to_owned(), "Show all Paths"));
        out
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
    pub tabs: Vec<Rect>,
    pub discard: Rect,
    pub apply: Rect,
    /// The dropdown of each of [`Role::ALL`].
    pub keys: Vec<ComboGeom>,
    pub reverse: Rect,
    pub both: Rect,
    pub box_zoom: Rect,
    /// The dropdown of what the cursor snaps to.
    pub snap: ComboGeom,
    /// The dropdown of the key that turns the map, in the other tab.
    pub rotate: ComboGeom,
    pub table: Vec<(String, &'static str)>,
}

impl Default for Geom {
    fn default() -> Geom {
        let none = Rect::NOTHING;
        let (keys, table) = (Vec::new(), Vec::new());
        let menu = || ComboGeom { id: None, button: none, items: Vec::new() };
        Geom {
            rect: none,
            tabs: Vec::new(),
            discard: none,
            apply: none,
            keys,
            reverse: none,
            both: none,
            box_zoom: none,
            snap: menu(),
            rotate: menu(),
            table,
        }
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
const AROUND: f32 = 412.0;
/// The dropdown of what the cursor snaps to.
const SNAP_W: f32 = 232.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    TimeSeries,
    Geospatial,
}

/// Which tab of the dialog is open, and how high the first one is: the other is no less, for the
/// tabs to stay where they are.
#[derive(Clone, Copy, Debug, Default)]
pub struct Showing {
    pub tab: Tab,
    height: f32,
}

/// Options ▸ Controls: a dialog over everything else. `draft` is what is picked in it, which
/// Apply takes over and Discard, or Escape, throws away.
///
/// Some(true) when it is to be applied, Some(false) when it is to be discarded, and None
/// while it is open.
pub fn window(
    ctx: &egui::Context,
    draft: &mut Controls,
    showing: &mut Showing,
    geom: &mut Geom,
) -> Option<bool> {
    let mut answer = None;
    let modal = carbon::modal(ctx, "controls", MODAL_W, |ui| {
        carbon::modal_body(ui, "Controls", |ui| {
            let tabs = [(Tab::TimeSeries, "Time Series"), (Tab::Geospatial, "Geospatial")];
            geom.tabs = carbon::tabs(ui, &mut showing.tab, &tabs);
            let room = ui.ctx().content_rect().height();
            if showing.tab == Tab::Geospatial {
                ui.scope(|ui| {
                    ui.set_min_height(showing.height.min(room - AROUND + 4.0 * ROW_H));
                    of_map(ui, draft, geom);
                });
                return;
            }
            let all = ui.scope(|ui| of_plots(ui, draft, geom)).response.rect;
            showing.height = all.height();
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

/// What the mouse does on a map.
fn of_map(ui: &mut Ui, draft: &mut Controls, geom: &mut Geom) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add(egui::Label::new("Rotate Modifier").extend())
            .hint("Held, the wheel turns the map of the Earth around where the cursor is");
        let choices = ROTATE_KEYS.map(|key| (key, key.label().to_owned()));
        let at = Some(&mut geom.rotate);
        pick_menu(ui, "rotate", &mut draft.rotate, &choices, KEY_W, at);
    });
    ui.add_space(8.0);
    let most = (ui.ctx().content_rect().height() - AROUND).max(4.0 * ROW_H);
    egui::ScrollArea::vertical()
        .max_height(most)
        .show(ui, |ui| table(ui, vec![draft.map_table()], geom));
}

/// What it does on a plot.
fn of_plots(ui: &mut Ui, draft: &mut Controls, geom: &mut Geom) {
    ui.add_space(8.0);
    keys(ui, draft, geom);
    ui.add_space(8.0);
    let most = (ui.ctx().content_rect().height() - AROUND).max(4.0 * ROW_H);
    egui::ScrollArea::vertical()
        .max_height(most)
        .show(ui, |ui| table(ui, draft.table().into(), geom));
    ui.add_space(8.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let reverse = carbon::checkbox(ui, &mut draft.reverse_scroll, "Reverse Scrolling");
    geom.reverse = reverse.rect;
    reverse.hint("Turns the wheel the other way round, on the plots and on the timeline");
    let both = carbon::checkbox(ui, &mut draft.scroll_both, "Scrollwheel also scrolls Vertical");
    geom.both = both.rect;
    both.hint(format!(
        "The wheel alone zooms both directions, and {} with it only the horizontal one. \
                 Off, it is the other way round.",
        draft.horizontal.label()
    ));
    let region = "Flat or Narrow Zoom Region selects all of the other Direction";
    let region = carbon::checkbox(ui, &mut draft.box_zoom, region);
    geom.box_zoom = region.rect;
    region.hint(
        "A zoom region that is drawn with hardly any height zooms the time alone, and one with \
         hardly any width the values alone. Off, it zooms to just what is in it.",
    );
    ui.add_space(8.0);
    let choices = Snap::ALL.map(|snap| (snap, snap.label().to_owned()));
    pick_menu(ui, "snap", &mut draft.snap, &choices, SNAP_W, Some(&mut geom.snap));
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

/// Gestures and what they do: a Carbon structured list for each part of them -- those of the view
/// and those of a plot -- with a strong line above and below it.
fn table(ui: &mut Ui, parts: Vec<Vec<(String, &'static str)>>, geom: &mut Geom) {
    let t = carbon::of(ui);
    ui.spacing_mut().item_spacing.y = 0.0;
    let width = ui.available_width();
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
    fn a_band_says_how_far_it_is_from_being_another() {
        use egui::Vec2;
        const N: Modifiers = Modifiers::NONE;
        let c = Controls::default();
        let pane = Rect::from_min_max(Pos2::ZERO, Pos2::new(1000.0, 600.0));
        let from = Pos2::new(300.0, 200.0);
        // What is drawn for a band that goes so far from there.
        let marks = |c: &Controls, m: Modifiers, by: Vec2| {
            let to = from + by;
            let region = Rect::from_two_pos(from, to);
            let region = match c.band_axes(m, [from, to]) {
                Axes::X => region.with_min_y(pane.top()).with_max_y(pane.bottom()),
                Axes::Y => region.with_min_x(pane.left()).with_max_x(pane.right()),
                Axes::Both => region,
            };
            (c.band_marks(m, [from, to], region), region)
        };
        let ends = |mark: &Vec<Pos2>| (mark[1], mark[2]);
        // One of a time is between two brackets, as high as the pointer can go up and down.
        for (wide, most) in [(15.0, 9.0), (25.0, 15.0), (200.0, 20.0), (-200.0, 20.0)] {
            let (of, region) = marks(&c, N, Vec2::new(wide, 3.0));
            let at: Vec<_> = of.iter().map(ends).collect();
            let is = |x: f32| (Pos2::new(x, from.y - most), Pos2::new(x, from.y + most));
            assert_eq!(at, [is(region.left()), is(region.right())], "{wide}");
            for side in [-1.0, 1.0] {
                let axes = |high: f32| c.band_axes(N, [from, from + Vec2::new(wide, side * high)]);
                assert_eq!(axes(most - 0.5), Axes::X, "{wide}");
                assert_ne!(axes(most + 0.5), Axes::X, "{wide}");
            }
        }
        // One of values is between two that lie.
        for (high, most) in [(25.0, 15.0), (-150.0, 20.0)] {
            let (of, region) = marks(&c, N, Vec2::new(2.0, high));
            let at: Vec<_> = of.iter().map(ends).collect();
            let is = |y: f32| (Pos2::new(from.x - most, y), Pos2::new(from.x + most, y));
            assert_eq!(at, [is(region.top()), is(region.bottom())], "{high}");
            assert_eq!(c.band_axes(N, [from, from + Vec2::new(most + 0.5, high)]), Axes::Both);
        }
        // A box has its corners marked, inside of it.
        let (of, region) = marks(&c, N, Vec2::new(150.0, 80.0));
        assert_eq!(of.len(), 4);
        assert!(of.iter().flatten().all(|p| region.contains(*p)));
        // Nothing for what is too small to be a region, or for what the keys say, or without it.
        assert!(marks(&c, N, Vec2::new(9.0, 2.0)).0.is_empty());
        for m in [H, V] {
            assert!(marks(&c, m, Vec2::new(150.0, 3.0)).0.is_empty());
        }
        let off = Controls { box_zoom: false, ..c };
        assert!(marks(&off, N, Vec2::new(150.0, 3.0)).0.is_empty());
    }

    #[test]
    fn the_wheel_turns_the_map_with_shift_or_ctrl() {
        let c = Controls::default();
        assert!(c.rotates(Modifiers::SHIFT) && !c.rotates(Modifiers::CTRL) && !c.rotates(T));
        assert!(!c.rotates(Modifiers::NONE));
        let rows = c.map_table();
        assert_eq!(rows[3], ("Scrollwheel".to_owned(), "Zoom Map"));
        assert!(rows[4].0 == "Shift + Scrollwheel" && rows[4].1.starts_with("Rotate Map"));
        // It is the plots' keys that these go by.
        assert!(rows[1].0 == "Ctrl + Left Mouse" && rows[1].1.contains("Vertical"));
        let c = Controls { rotate: Key::Ctrl, ..c };
        assert_eq!(c.map_table()[4].0, "Ctrl + Scrollwheel");
        assert_eq!(c.checked(), c);
        // Others are only in a file that was edited by hand, and the rest of that stays.
        let wrong = Controls { rotate: Key::X, reverse_scroll: true, ..c };
        assert_eq!(wrong.checked(), Controls { rotate: Key::Shift, ..wrong });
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
Ctrl + Double Click Left Mouse | Fit Points in View only in Vertical Direction
Shift + Double Click Left Mouse | Fit Points in View only in Horizontal Direction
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
        let (out, now) = c.translate(&events, V, false, &mut Pressed::default());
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
        let mut drag = Pressed::default();
        c.translate(&[left(from, true, V)], V, false, &mut drag);
        assert_eq!(drag.view, Some(from));
        let (out, _) = c.translate(&[Event::PointerMoved(to)], V, false, &mut drag);
        assert_eq!(out, [Event::PointerMoved(Pos2::new(50.0, 75.0))]);
        // The key let go of, or the other one taken, is as if it had been so all along.
        let (out, _) = c.translate(&[Event::PointerMoved(to)], H, false, &mut drag);
        assert_eq!(out, [Event::PointerMoved(Pos2::new(90.0, 60.0))]);
        let (out, _) = c.translate(&[left(to, false, Modifiers::NONE)], H, false, &mut drag);
        assert_eq!(out, [left(to, false, Modifiers::NONE)]);
        assert_eq!(drag.view, None);
        let (out, _) = c.translate(&[Event::PointerMoved(to)], V, false, &mut drag);
        assert_eq!(out, [Event::PointerMoved(to)], "no drag, nothing confined");
    }

    #[test]
    fn a_band_that_is_hardly_high_is_of_a_time_and_one_hardly_wide_of_values() {
        let from = Pos2::new(100.0, 200.0);
        let of = |x: f32, y: f32| boxed(from, from + egui::vec2(x, y));
        // However wide it is, so little up and down is none.
        assert_eq!([of(300.0, 5.0), of(-300.0, -19.0), of(6.0, 7.0)], [Axes::X; 3]);
        assert_eq!([of(5.0, 300.0), of(-19.0, -300.0), of(8.0, 15.0)], [Axes::Y; 3]);
        // A box of some height is one, be it small or long.
        assert_eq!([of(300.0, 21.0), of(21.0, 300.0), of(15.0, 12.0)], [Axes::Both; 3]);

        // plotcore is told while it is drawn, and again when it is let go of.
        let c = Controls::default();
        let right = |pos, pressed, m| press(pos, PointerButton::Secondary, pressed, m);
        let drawn = |c: &Controls, by: egui::Vec2, m: Modifiers| {
            let mut at = Pressed::default();
            let to = from + by;
            c.translate(&[right(from, true, m)], m, false, &mut at);
            let (out, held) = c.translate(&[Event::PointerMoved(to)], m, false, &mut at);
            assert_eq!(out, [Event::PointerMoved(to)]);
            let (out, after) = c.translate(&[right(to, false, m)], m, false, &mut at);
            assert_eq!((out, after), (vec![right(to, false, held)], c.axes(m).keys()));
            assert_eq!(at, Pressed::default());
            held
        };
        let (flat, narrow) = (egui::vec2(200.0, 4.0), egui::vec2(4.0, 200.0));
        let (x, y) = (Axes::X.keys(), Axes::Y.keys());
        assert_eq!(drawn(&c, flat, Modifiers::NONE), x);
        assert_eq!(drawn(&c, narrow, Modifiers::NONE), y);
        assert_eq!(drawn(&c, egui::vec2(200.0, 90.0), Modifiers::NONE), Modifiers::NONE);
        // A key says it whatever it looks like, and both of them that it is just what it is.
        assert_eq!((drawn(&c, flat, V), drawn(&c, narrow, H)), (y, x));
        assert_eq!(drawn(&c, flat, V | H), Modifiers::NONE);
        // It can be switched off, and is on in settings from before it was there.
        let off = Controls { box_zoom: false, ..c };
        assert_eq!(drawn(&off, flat, Modifiers::NONE), Modifiers::NONE);
        assert!(ron::from_str::<Controls>("(reverse_scroll: true)").unwrap().box_zoom);
    }

    #[test]
    fn what_moves_a_plot_does_not_reach_plotcore() {
        let c = Controls::default();
        let at = Pos2::new(50.0, 60.0);
        let events = [press(at, PointerButton::Primary, true, T), wheel(2.0, T), wheel(1.0, T | V)];
        let mut drag = Pressed::default();
        let (out, _) = c.translate(&events, T, false, &mut drag);
        assert_eq!((out, drag.view), (vec![], None));
        assert!((c.scaling(&events, false) - 1.1f64.powi(3)).abs() < 1e-12);
        let c = Controls { reverse_scroll: true, ..c };
        assert!((c.scaling(&events, false) - 1.1f64.powi(-3)).abs() < 1e-12);
        assert_eq!(c.scaling(&[wheel(2.0, V)], false), 1.0);
        // The X is in no event: it is said beside them.
        let c = Controls { transform: Key::X, ..Controls::default() };
        let left = |m| press(at, PointerButton::Primary, true, m);
        let events = [left(Modifiers::NONE), wheel(1.0, Modifiers::NONE)];
        assert_eq!(c.translate(&events, V, true, &mut drag).0, []);
        assert_eq!((drag.view, c.scaling(&events, true)), (None, 1.1));
        assert_eq!(c.translate(&events, V, false, &mut drag).0.len(), 2);
        assert_eq!((drag.view, c.scaling(&events, false)), (Some(at), 1.0));
    }
}
