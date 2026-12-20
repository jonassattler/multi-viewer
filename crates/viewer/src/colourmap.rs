//! Colour maps: a series drawn in a colour for each of its values instead of one for all of them,
//! in its plot and beside its path on the map.
//!
//! A series has one, and it is the same wherever the series is drawn in it. The values its first
//! and its last colour stand for are values as the file has them, the least and the most of the
//! whole series until they are set: so a colour means the same however far a plot is zoomed in,
//! and whatever the plot makes of the values, as another unit.
//!
//! No colour is as bright as the ground it is drawn on, or it would not be seen there: a map that
//! goes from dark to bright ends before that, and of the others the colours that come too near
//! are made darker or brighter.

use std::sync::LazyLock;

use egui::{vec2, Color32, Mesh, Painter, Rect, Shape, Ui, Vec2};
use plotcore::Rgba;

use crate::app::{Action, App};
use crate::carbon::{self, Hint};
use crate::files::SeriesKey;

/// How many colours a map is given by, evenly along it; between two of them it goes over.
pub const COLOURS: usize = 17;

pub type Ramp = [Color32; COLOURS];

/// The colours there are to choose from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scheme {
    #[default]
    Viridis,
    Plasma,
    Inferno,
    Turbo,
    BlueRed,
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

const VIRIDIS: &[Color32] = &[
    hex(0x440154),
    hex(0x482576),
    hex(0x414487),
    hex(0x35608d),
    hex(0x2a788e),
    hex(0x21908d),
    hex(0x22a884),
    hex(0x43bf71),
    hex(0x7ad151),
    hex(0xbbdf27),
    hex(0xfde725),
];
const PLASMA: &[Color32] = &[
    hex(0x0d0887),
    hex(0x41049d),
    hex(0x6a00a8),
    hex(0x8f0da4),
    hex(0xb12a90),
    hex(0xcc4778),
    hex(0xe16462),
    hex(0xf2844b),
    hex(0xfca636),
    hex(0xfcce25),
    hex(0xf0f921),
];
const INFERNO: &[Color32] = &[
    hex(0x000004),
    hex(0x160b39),
    hex(0x420a68),
    hex(0x6a176e),
    hex(0x932667),
    hex(0xbc3754),
    hex(0xdd513a),
    hex(0xf37819),
    hex(0xfca50a),
    hex(0xf6d746),
    hex(0xfcffa4),
];
const TURBO: &[Color32] = &[
    hex(0x30123b),
    hex(0x4145ab),
    hex(0x4675ed),
    hex(0x39a2fc),
    hex(0x1bcfd4),
    hex(0x24eca6),
    hex(0x61fc6c),
    hex(0xa4fc3b),
    hex(0xd1e834),
    hex(0xf3c63a),
    hex(0xfe9b2d),
    hex(0xf36315),
    hex(0xd93806),
    hex(0xb11901),
    hex(0x7a0402),
];
/// Out of Carbon's blues, greys and reds, on a light ground and on a dark one: the middle is what
/// is the nearest to the ground.
const BLUE_RED: [&[Color32]; 2] = [
    &[hex(0x002d9c), hex(0x4589ff), hex(0xa8a8a8), hex(0xfa4d56), hex(0x750e13)],
    &[hex(0xa6c8ff), hex(0x4589ff), hex(0x6f6f6f), hex(0xfa4d56), hex(0xffb3b8)],
];

/// The least contrast a colour has to the ground, as the web's guidelines reckon it. An edge
/// around the line helps the colours that have no more.
const LEAST: f32 = 2.0;

impl Scheme {
    pub const ALL: [Scheme; 5] =
        [Scheme::Viridis, Scheme::Plasma, Scheme::Inferno, Scheme::Turbo, Scheme::BlueRed];

    pub fn label(self) -> &'static str {
        match self {
            Scheme::Viridis => "Viridis",
            Scheme::Plasma => "Plasma",
            Scheme::Inferno => "Inferno",
            Scheme::Turbo => "Turbo",
            Scheme::BlueRed => "Blue to Red",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Scheme::Viridis => "From blue over green to yellow, ever brighter",
            Scheme::Plasma => "From blue over purple to yellow, ever brighter",
            Scheme::Inferno => "From purple over red to yellow, ever brighter",
            Scheme::Turbo => "A rainbow: it tells the most values apart",
            Scheme::BlueRed => "From blue over gray to red: for values around a middle",
        }
    }

    /// Its colours on a light ground or on a dark one.
    pub fn ramp(self, dark: bool) -> &'static Ramp {
        static ALL: LazyLock<[[Ramp; 2]; Scheme::ALL.len()]> =
            LazyLock::new(|| Scheme::ALL.map(|s| [false, true].map(|dark| s.fitted(dark))));
        &ALL[self as usize][usize::from(dark)]
    }

    /// Its colours as far as they can be seen on the ground.
    fn fitted(self, dark: bool) -> Ramp {
        let ground = carbon::tokens(dark).background;
        let seen = |c: Color32| contrast(c, ground) >= LEAST;
        let even = |i: usize, n: usize| i as f32 / (n - 1) as f32;
        let colours = match self {
            Scheme::Viridis => VIRIDIS,
            Scheme::Plasma => PLASMA,
            Scheme::Inferno => INFERNO,
            Scheme::Turbo | Scheme::BlueRed => {
                let colours = match self {
                    Scheme::Turbo => TURBO,
                    _ => BLUE_RED[usize::from(dark)],
                };
                let away = if dark { Color32::WHITE } else { Color32::BLACK };
                return std::array::from_fn(|i| {
                    let colour = along(colours, even(i, COLOURS));
                    let mut steps = (0..=20).map(|k| along(&[colour, away], even(k, 21)));
                    steps.find(|c| seen(*c)).unwrap_or(colour)
                });
            }
        };
        // From dark to bright: one of its ends is too near to the ground.
        const FINE: usize = 201;
        let mut good = (0..FINE).map(|i| even(i, FINE)).filter(|&at| seen(along(colours, at)));
        let first = good.next().unwrap_or(0.0);
        let last = good.next_back().unwrap_or(1.0);
        std::array::from_fn(|i| along(colours, first + (last - first) * even(i, COLOURS)))
    }
}

/// How far two colours are apart in brightness, from 1, not at all, to 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let [r, g, b, _] = egui::Rgba::from(c).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// The colour at a part of the way along some, which are as far from one another.
pub fn along(colours: &[Color32], part: f32) -> Color32 {
    let Some(last) = colours.len().checked_sub(1) else { return Color32::TRANSPARENT };
    let at = part.clamp(0.0, 1.0) * last as f32;
    let i = (at as usize).min(last.saturating_sub(1));
    let (a, b) = (colours[i], colours[(i + 1).min(last)]);
    let mixed = |a: u8, b: u8| {
        (f32::from(a) + (f32::from(b) - f32::from(a)) * (at - i as f32)).round() as u8
    };
    Color32::from_rgb(mixed(a.r(), b.r()), mixed(a.g(), b.g()), mixed(a.b(), b.b()))
}

// --- what is set ----------------------------------------------------------------------------

/// The colour map of a series, as it is set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColourMap {
    pub scheme: Scheme,
    /// The values its first and its last colour stand for, as the file has them. None, and they
    /// are the least and the most of the whole series. The first can be the larger one.
    pub range: Option<[f64; 2]>,
    /// The plot is drawn in it. On the map a series has no other colour.
    pub in_plot: bool,
}

/// Which colour a value has.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    /// What the first and the last of its colours stand for, the first less than the last.
    pub range: [f64; 2],
    pub colours: Ramp,
}

impl Scale {
    pub fn new([from, to]: [f64; 2], colours: &Ramp) -> Scale {
        let (mut range, mut colours) = ([from, to], *colours);
        if from > to {
            range.reverse();
            colours.reverse();
        }
        // A series that is always at one value has the colour in the middle.
        let [lo, hi] = range;
        let large = lo.abs().max(hi.abs());
        if hi - lo <= large * 1e-12 {
            let half = (large * 1e-9).max(0.5);
            range = [lo - half, hi + half];
        }
        Scale { range, colours }
    }

    /// The colour of a value, that of an end past it.
    pub fn colour(&self, value: f64) -> Color32 {
        let [lo, hi] = self.range;
        along(&self.colours, ((value - lo) / (hi - lo)) as f32)
    }

    /// Its colours and what each stands for, as plotcore has them.
    pub fn stops(&self) -> Vec<(f64, Rgba)> {
        let [lo, hi] = self.range;
        let at = |i: usize| lo + (hi - lo) * i as f64 / (COLOURS - 1) as f64;
        let colours = self.colours.iter().enumerate();
        colours.map(|(i, c)| (at(i), crate::pane::rgba(*c, 1.0))).collect()
    }

    pub fn swatch(&self) -> Swatch {
        Swatch::Many(self.colours)
    }
}

/// What a plot makes of a series' values: it moves and scales them, and has them in another unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shows {
    pub offset: f64,
    pub scale: f64,
    pub factor: f64,
}

impl Shows {
    pub fn value(&self, v: f64) -> f64 {
        (v + self.offset) * self.scale * self.factor
    }

    /// The value the file has where the plot shows `shown`; None where nobody can tell.
    pub fn back(&self, shown: f64) -> Option<f64> {
        let by = self.scale * self.factor;
        Some(shown / by - self.offset).filter(|v| v.is_finite() && by != 0.0)
    }
}

impl App {
    pub fn colour_map(&self, key: SeriesKey) -> ColourMap {
        self.colour_maps.get(&key).copied().unwrap_or_default()
    }

    /// What the plot of a series makes of its values.
    pub fn shows(&self, key: SeriesKey) -> Shows {
        let t = self.transform(key);
        let factor = self.conversion(key).map_or(1.0, |c| c.factor);
        Shows { offset: t.offset, scale: t.scale, factor }
    }

    /// The least and the most of a whole series, once it has been read.
    fn least_and_most(&self, key: SeriesKey) -> Option<[f64; 2]> {
        let s = self.samples_of(key)?.stats.filter(|s| s.valid > 0)?;
        Some([s.min, s.max])
    }

    /// The colours of a series' values, as the file has them, on a light ground or a dark one:
    /// what it is drawn in on the map. None until it has been read.
    pub fn scale_in(&self, key: SeriesKey, dark: bool) -> Option<Scale> {
        let map = self.colour_map(key);
        let range = map.range.or_else(|| self.least_and_most(key))?;
        Some(Scale::new(range, map.scheme.ramp(dark)))
    }

    /// The colours of its values as its plot shows them, if that is drawn in a colour map.
    pub fn plot_scale_in(&self, key: SeriesKey, dark: bool) -> Option<Scale> {
        let map = self.colour_map(key);
        let range = map.range.or_else(|| self.least_and_most(key)).filter(|_| map.in_plot)?;
        let shows = self.shows(key);
        Some(Scale::new(range.map(|v| shows.value(v)), map.scheme.ramp(dark)))
    }

    /// The colour a value of a series has in its plot, which shows it as `shown`.
    pub fn colour_at(&self, key: SeriesKey, shown: f64) -> Option<Color32> {
        let scale = self.plot_scale_in(key, self.dark);
        scale.map(|s| s.colour(shown)).or_else(|| self.colour_of(key))
    }

    /// What stands for a series on the map: there it has no other colours.
    pub fn map_swatch(&self, key: SeriesKey) -> Option<Swatch> {
        self.scale_in(key, self.dark).map(|s| s.swatch())
    }

    /// What stands for a series beside its name.
    pub fn swatch(&self, key: SeriesKey) -> Option<Swatch> {
        let mapped = self.plot_scale_in(key, self.dark);
        mapped.map(|s| s.swatch()).or_else(|| self.colour_of(key).map(Swatch::One))
    }
}

// --- beside a name --------------------------------------------------------------------------

/// What stands for a series beside its name: its colour, or those of its colour map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Swatch {
    One(Color32),
    Many(Ramp),
}

impl From<Color32> for Swatch {
    fn from(c: Color32) -> Swatch {
        Swatch::One(c)
    }
}

impl Swatch {
    /// As a dot of radius `r`, its colours from left to right.
    pub fn dot(&self, p: &Painter, centre: egui::Pos2, r: f32) {
        let colours = match self {
            Swatch::One(c) => {
                p.circle_filled(centre, r, *c);
                return;
            }
            Swatch::Many(colours) => colours,
        };
        const STEPS: u32 = 20;
        // Over the last pixel it goes out, as egui has the edge of a circle.
        let soft = 0.5 / p.pixels_per_point();
        let mut mesh = Mesh::default();
        for i in 0..=STEPS {
            let (up, left) = (std::f32::consts::PI * i as f32 / STEPS as f32).sin_cos();
            let ink = along(colours, (1.0 - left) / 2.0);
            let clear = Color32::TRANSPARENT;
            let edge = [(-up, r + soft, clear), (-up, r - soft, ink), (up, r - soft, ink)];
            for (up, reach, ink) in edge.into_iter().chain([(up, r + soft, clear)]) {
                mesh.colored_vertex(centre + reach * vec2(-left, up), ink);
            }
            if i < STEPS {
                for k in 4 * i..4 * i + 3 {
                    mesh.add_triangle(k, k + 1, k + 4);
                    mesh.add_triangle(k + 1, k + 4, k + 5);
                }
            }
        }
        p.add(Shape::mesh(mesh));
    }
}

/// Some colours over a rectangle, from left to right, or from the bottom up if it is `upright`.
pub fn paint_ramp(p: &Painter, rect: Rect, colours: &[Color32], upright: bool) {
    let mut mesh = Mesh::default();
    let last = colours.len().saturating_sub(1).max(1);
    for (i, &c) in colours.iter().enumerate() {
        let part = i as f32 / last as f32;
        let ends = if upright {
            let y = rect.bottom() - rect.height() * part;
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)]
        } else {
            let x = rect.left() + rect.width() * part;
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())]
        };
        for at in ends {
            mesh.colored_vertex(at, c);
        }
        if i > 0 {
            let k = 2 * i as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
    p.add(Shape::mesh(mesh));
}

// --- the menu -------------------------------------------------------------------------------

/// How large the piece of a map before its name is, in a menu.
const PIECE: Vec2 = vec2(64.0, 12.0);
/// How wide the field of a value is there.
const VALUE_W: f32 = 88.0;

/// What sets the colour map of a series, in a menu:
///
/// ```text
/// (•) One Color
/// ( ) ▒▒▒▒▓▓▓▓ Viridis
/// …
/// --------------------
/// Range [km/h]
/// [ 0.2 ] to [ 121.5 ]
/// Whole Series
/// ```
///
/// Without the first, where the series is drawn in a colour map in any case, as on the map. Where
/// its items are goes into `seen`.
pub fn menu(
    ui: &mut Ui,
    app: &App,
    key: SeriesKey,
    in_plot: bool,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let is = app.colour_map(key);
    let mut map = is;
    let used = !in_plot || is.in_plot;
    let mut scheme = used.then_some(is.scheme);
    if in_plot {
        carbon::in_menu(ui, |ui| {
            let one = carbon::radio_value(ui, &mut scheme, None, "One Color");
            seen.push(("One Color".to_owned(), one.rect));
        });
    }
    for s in Scheme::ALL {
        carbon::in_menu(ui, |ui| {
            ui.horizontal(|ui| {
                let button = carbon::radio_value(ui, &mut scheme, Some(s), "");
                let (rect, piece) = ui.allocate_exact_size(PIECE, egui::Sense::click());
                paint_ramp(ui.painter(), rect, s.ramp(app.dark), false);
                let name = egui::Label::new(s.label()).sense(egui::Sense::click());
                let name = ui.add(name.extend());
                if piece.clicked() || name.clicked() {
                    scheme = Some(s);
                }
                let all = button.rect.union(name.rect);
                seen.push((s.label().to_owned(), all));
                name.hint(s.hint());
            })
        });
    }
    if scheme != used.then_some(is.scheme) {
        map.scheme = scheme.unwrap_or(map.scheme);
        map.in_plot = if in_plot { scheme.is_some() } else { map.in_plot };
    }
    carbon::menu_divider(ui);
    range(ui, app, key, &mut map, used, seen);
    if map != is {
        acts.push(Action::SetColourMap(key, map));
    }
}

/// The values the first and the last colour stand for, as the plot shows them.
fn range(
    ui: &mut Ui,
    app: &App,
    key: SeriesKey,
    map: &mut ColourMap,
    used: bool,
    seen: &mut Vec<(String, Rect)>,
) {
    let unit = crate::pane::unit_shown(app, key);
    let heading = if unit.is_empty() { "Range".to_owned() } else { format!("Range [{unit}]") };
    carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, heading)));
    let shows = app.shows(key);
    let whole = app.least_and_most(key);
    let now = map.range.or(whole);
    let can = used && now.is_some_and(|r| r.iter().all(|v| shows.back(shows.value(*v)).is_some()));
    let [from, to] = now.unwrap_or([0.0, 1.0]).map(|v| shows.value(v));
    ui.add_enabled_ui(can, |ui| {
        carbon::in_menu(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let speed = ((to - from).abs() / 200.0).max(1e-9);
                let mut set = [from, to];
                let mut field = |ui: &mut Ui, n: usize, name: &str| {
                    let value = egui::DragValue::new(&mut set[n]).speed(speed).max_decimals(6);
                    let field = ui.add_sized([VALUE_W, 24.0], value.clip_text(true));
                    carbon::underline(ui, field.rect);
                    seen.push((name.to_owned(), field.rect));
                    field.changed()
                };
                let mut changed = field(ui, 0, "Range from");
                ui.label("to");
                changed |= field(ui, 1, "Range to");
                if let (true, [Some(a), Some(b)]) = (changed, set.map(|v| shows.back(v))) {
                    map.range = Some([a, b]);
                }
            })
        });
    });
    let reset =
        ui.add_enabled_ui(used && map.range.is_some(), |ui| carbon::menu_item(ui, "Whole Series"));
    seen.push(("Whole Series".to_owned(), reset.inner.rect));
    let hint = "From the least to the most of all its values";
    if reset.inner.hint(hint).hint_disabled(hint).clicked() {
        map.range = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_colour_is_seen_on_its_ground() {
        for scheme in Scheme::ALL {
            for dark in [false, true] {
                let ground = carbon::tokens(dark).background;
                for (i, c) in scheme.ramp(dark).iter().enumerate() {
                    let apart = contrast(*c, ground);
                    assert!(apart >= LEAST - 0.05, "{scheme:?} {i} on dark {dark}: {apart}");
                }
            }
        }
    }

    #[test]
    fn a_map_from_dark_to_bright_stays_one() {
        let light = |c: &Color32| contrast(*c, Color32::BLACK);
        for scheme in [Scheme::Viridis, Scheme::Plasma, Scheme::Inferno] {
            for dark in [false, true] {
                let ramp = scheme.ramp(dark);
                assert!(ramp.windows(2).all(|w| light(&w[0]) < light(&w[1]) + 0.02), "{scheme:?}");
                let [first, last] = [ramp[0], ramp[COLOURS - 1]];
                assert!(light(&last) / light(&first) > 2.0, "{scheme:?} on dark {dark}");
            }
        }
    }

    #[test]
    fn a_value_has_the_colour_at_its_place_in_the_range() {
        let ramp = Scheme::Viridis.ramp(true);
        let scale = Scale::new([10.0, 26.0], ramp);
        assert_eq!(scale.colour(10.0), ramp[0]);
        assert_eq!(scale.colour(18.0), ramp[8]);
        assert_eq!([scale.colour(-1e300), scale.colour(1e300)], [ramp[0], ramp[16]]);
        // The other way round its colours are too.
        let turned = Scale::new([26.0, 10.0], ramp);
        assert_eq!(turned.range, [10.0, 26.0]);
        assert_eq!([turned.colour(10.0), turned.colour(26.0)], [ramp[16], ramp[0]]);
        let rising = |s: &Scale| s.stops().windows(2).all(|w| w[0].0 < w[1].0);
        assert!(rising(&scale) && rising(&turned));
        // One that never changes has a colour too, however large it is.
        for value in [0.0, 5.0, -3e15] {
            let one = Scale::new([value, value], ramp);
            assert!(rising(&one), "{value}");
            assert_eq!(one.colour(value), ramp[8], "{value}");
        }
    }

    #[test]
    fn what_a_plot_shows_is_read_back() {
        let shows = Shows { offset: 2.0, scale: -3.0, factor: 3.6 };
        assert!((shows.back(shows.value(7.5)).unwrap() - 7.5).abs() < 1e-12);
        assert_eq!(Shows { scale: 0.0, ..shows }.back(1.0), None);
    }
}
