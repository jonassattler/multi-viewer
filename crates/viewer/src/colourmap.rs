//! Colour maps: a series drawn in a colour for each of its values instead of one for all of them,
//! in its plot and beside its path on the map.
//!
//! A series has one, and it is the same wherever the series is drawn in it. The values its first
//! and its last colour stand for are values as the file has them, the least and the most of the
//! whole series until they are set: so a colour means the same however far a plot is zoomed in,
//! and whatever the plot makes of the values, as another unit.
//!
//! The colours are the same on a light ground and on a dark one, and all of those a map has: one that
//! is as bright as the ground is told from that by the edge around the line. Who does not want them
//! picks the part of the map that is used, and whichever way round.

use egui::{vec2, Color32, Mesh, Painter, Rect, Shape, Ui, Vec2};
use plotcore::Rgba;

use crate::app::{Action, App};
use crate::carbon::{self, Hint};
use crate::files::SeriesKey;
use crate::pixels::Pixels;
use crate::slider::{Hold, Moved, Slider};
use crate::tr;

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
    Blue,
    Purple,
    Cyan,
    Teal,
    BlueRed,
    RedCyan,
    PurpleTeal,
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
/// The families of Carbon's colours, each from its lightest to its darkest: its palettes for data
/// that is all one way.
const BLUE: &[Color32] = &[
    hex(0xedf5ff),
    hex(0xd0e2ff),
    hex(0xa6c8ff),
    hex(0x78a9ff),
    hex(0x4589ff),
    hex(0x0f62fe),
    hex(0x0043ce),
    hex(0x002d9c),
    hex(0x001d6c),
    hex(0x001141),
];
const PURPLE: &[Color32] = &[
    hex(0xf6f2ff),
    hex(0xe8daff),
    hex(0xd4bbff),
    hex(0xbe95ff),
    hex(0xa56eff),
    hex(0x8a3ffc),
    hex(0x6929c4),
    hex(0x491d8b),
    hex(0x31135e),
    hex(0x1c0f30),
];
const CYAN: &[Color32] = &[
    hex(0xe5f6ff),
    hex(0xbae6ff),
    hex(0x82cfff),
    hex(0x33b1ff),
    hex(0x1192e8),
    hex(0x0072c3),
    hex(0x00539a),
    hex(0x003a6d),
    hex(0x012749),
    hex(0x061727),
];
const TEAL: &[Color32] = &[
    hex(0xd9fbfb),
    hex(0x9ef0f0),
    hex(0x3ddbd9),
    hex(0x08bdba),
    hex(0x009d9a),
    hex(0x007d79),
    hex(0x005d5d),
    hex(0x004144),
    hex(0x022b30),
    hex(0x081a1c),
];
/// Carbon's palettes for data that goes either way from a middle, which is where they are the
/// lightest: those it has, and the blues and the reds put together as it does that.
const BLUE_RED: &[Color32] = &[
    hex(0x002d9c),
    hex(0x0043ce),
    hex(0x0f62fe),
    hex(0x4589ff),
    hex(0x78a9ff),
    hex(0xa6c8ff),
    hex(0xd0e2ff),
    hex(0xedf5ff),
    hex(0xfff1f1),
    hex(0xffd7d9),
    hex(0xffb3b8),
    hex(0xff8389),
    hex(0xfa4d56),
    hex(0xda1e28),
    hex(0xa2191f),
    hex(0x750e13),
];
const RED_CYAN: &[Color32] = &[
    hex(0x750e13),
    hex(0xa2191f),
    hex(0xda1e28),
    hex(0xfa4d56),
    hex(0xff8389),
    hex(0xffb3b8),
    hex(0xffd7d9),
    hex(0xfff1f1),
    hex(0xe5f6ff),
    hex(0xbae6ff),
    hex(0x82cfff),
    hex(0x33b1ff),
    hex(0x1192e8),
    hex(0x0072c3),
    hex(0x00539a),
    hex(0x003a6d),
];
const PURPLE_TEAL: &[Color32] = &[
    hex(0x491d8b),
    hex(0x6929c4),
    hex(0x8a3ffc),
    hex(0xa56eff),
    hex(0xbe95ff),
    hex(0xd4bbff),
    hex(0xe8daff),
    hex(0xf6f2ff),
    hex(0xd9fbfb),
    hex(0x9ef0f0),
    hex(0x3ddbd9),
    hex(0x08bdba),
    hex(0x009d9a),
    hex(0x007d79),
    hex(0x005d5d),
    hex(0x004144),
];

impl Scheme {
    pub const ALL: [Scheme; 11] = [
        Scheme::Viridis,
        Scheme::Plasma,
        Scheme::Inferno,
        Scheme::Turbo,
        Scheme::Blue,
        Scheme::Purple,
        Scheme::Cyan,
        Scheme::Teal,
        Scheme::BlueRed,
        Scheme::RedCyan,
        Scheme::PurpleTeal,
    ];

    /// How they are listed: those of many colours, those of one, and those around a middle.
    pub fn groups() -> [(&'static str, &'static [Scheme]); 3] {
        [
            (
                tr!("plots-maps-many"),
                &[Scheme::Viridis, Scheme::Plasma, Scheme::Inferno, Scheme::Turbo],
            ),
            (tr!("plots-maps-one"), &[Scheme::Blue, Scheme::Purple, Scheme::Cyan, Scheme::Teal]),
            (tr!("plots-maps-middle"), &[Scheme::BlueRed, Scheme::RedCyan, Scheme::PurpleTeal]),
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Scheme::Viridis => "Viridis",
            Scheme::Plasma => "Plasma",
            Scheme::Inferno => "Inferno",
            Scheme::Turbo => "Turbo",
            Scheme::Blue => tr!("plots-map-blue"),
            Scheme::Purple => tr!("plots-map-purple"),
            Scheme::Cyan => tr!("plots-map-cyan"),
            Scheme::Teal => tr!("plots-map-teal"),
            Scheme::BlueRed => tr!("plots-map-blue-red"),
            Scheme::RedCyan => tr!("plots-map-red-cyan"),
            Scheme::PurpleTeal => tr!("plots-map-purple-teal"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Scheme::Viridis => tr!("plots-map-viridis.hint"),
            Scheme::Plasma => tr!("plots-map-plasma.hint"),
            Scheme::Inferno => tr!("plots-map-inferno.hint"),
            Scheme::Turbo => tr!("plots-map-turbo.hint"),
            Scheme::Blue | Scheme::Purple | Scheme::Cyan | Scheme::Teal => {
                tr!("plots-map-one.hint")
            }
            Scheme::BlueRed => tr!("plots-map-blue-red.hint"),
            Scheme::RedCyan => tr!("plots-map-red-cyan.hint"),
            Scheme::PurpleTeal => tr!("plots-map-purple-teal.hint"),
        }
    }

    /// All of its colours, as far from one another as they are here.
    fn colours(self) -> &'static [Color32] {
        match self {
            Scheme::Viridis => VIRIDIS,
            Scheme::Plasma => PLASMA,
            Scheme::Inferno => INFERNO,
            Scheme::Turbo => TURBO,
            Scheme::Blue => BLUE,
            Scheme::Purple => PURPLE,
            Scheme::Cyan => CYAN,
            Scheme::Teal => TEAL,
            Scheme::BlueRed => BLUE_RED,
            Scheme::RedCyan => RED_CYAN,
            Scheme::PurpleTeal => PURPLE_TEAL,
        }
    }

    /// Those of them that are from one `part` of the way along it to another.
    fn between(self, [a, b]: [f32; 2]) -> Ramp {
        let at = |i: usize| a + (b - a) * i as f32 / (COLOURS - 1) as f32;
        std::array::from_fn(|i| along(self.colours(), at(i)))
    }

    /// All of it.
    pub fn ramp(self) -> Ramp {
        self.between(ALL)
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

/// Black or white, whichever is told from `c` the best.
pub fn on_top_of(c: Color32) -> Color32 {
    if contrast(c, Color32::BLACK) >= contrast(c, Color32::WHITE) {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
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

/// All of a map, from its first colour to its last.
pub const ALL: [f32; 2] = [0.0, 1.0];
/// The least of a map that can be picked: less is one colour for every value.
const LEAST: f32 = 0.05;

/// The colour map of a series, as it is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColourMap {
    pub scheme: Scheme,
    /// The part of the map that is used, of 1, as the map is when it is not flipped.
    pub part: [f32; 2],
    /// It is the other way round: its last colour is that of the least value.
    pub flipped: bool,
    /// The values its first and its last colour stand for, as the file has them. None, and they
    /// are the least and the most of the whole series. The first can be the larger one.
    pub range: Option<[f64; 2]>,
    /// The plot is drawn in it. On the map a series has no other colour.
    pub in_plot: bool,
}

impl Default for ColourMap {
    fn default() -> ColourMap {
        ColourMap {
            scheme: Scheme::default(),
            part: ALL,
            flipped: false,
            range: None,
            in_plot: false,
        }
    }
}

impl ColourMap {
    /// Its colours, from that of the least value to that of the most.
    pub fn ramp(&self) -> Ramp {
        self.turned(self.scheme.between(self.part))
    }

    /// All colours of a map, as that would be used with this.
    fn turned(&self, mut ramp: Ramp) -> Ramp {
        if self.flipped {
            ramp.reverse();
        }
        ramp
    }

    /// The part that is used of the map as it is seen, flipped or not, or the part of the map that is
    /// seen as this one: the same either way.
    fn seen(&self, [a, b]: [f32; 2]) -> [f32; 2] {
        if self.flipped {
            [1.0 - b, 1.0 - a]
        } else {
            [a, b]
        }
    }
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
        colours.map(|(i, c)| (at(i), crate::figure::rgba(*c, 1.0))).collect()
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

    /// The colours of a series' values, as the file has them: what it is drawn in on the map. None
    /// until it has been read.
    pub fn scale(&self, key: SeriesKey) -> Option<Scale> {
        let map = self.colour_map(key);
        let range = map.range.or_else(|| self.least_and_most(key))?;
        Some(Scale::new(range, &map.ramp()))
    }

    /// The colours of its values as its plot shows them, if that is drawn in a colour map: a heat
    /// map always is, and a histogram never.
    pub fn plot_scale(&self, key: SeriesKey) -> Option<Scale> {
        let map = self.colour_map(key);
        let mapped = self.is_grid(key) || (map.in_plot && self.is_line(key));
        let range = map.range.or_else(|| self.least_and_most(key)).filter(|_| mapped)?;
        let shows = self.shows(key);
        Some(Scale::new(range.map(|v| shows.value(v)), &map.ramp()))
    }

    /// The colour a value of a series has in its plot, which shows it as `shown`.
    pub fn colour_at(&self, key: SeriesKey, shown: f64) -> Option<Color32> {
        let scale = self.plot_scale(key);
        scale.map(|s| s.colour(shown)).or_else(|| self.colour_of(key))
    }

    /// What stands for a series on the map: there it has no other colours.
    pub fn map_swatch(&self, key: SeriesKey) -> Option<Swatch> {
        self.scale(key).map(|s| s.swatch())
    }

    /// What stands for a series beside its name.
    pub fn swatch(&self, key: SeriesKey) -> Option<Swatch> {
        if let Some(each) = Swatch::each(&self.script_colours(key, self.dark)) {
            return Some(each);
        }
        let mapped = self.plot_scale(key);
        mapped.map(|s| s.swatch()).or_else(|| self.colour_of(key).map(Swatch::One))
    }
}

// --- beside a name --------------------------------------------------------------------------

/// What stands for a series beside its name: its colour, or those of its colour map; for highlights
/// the colours that their script gave them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Swatch {
    One(Color32),
    Many(Ramp),
    /// So many of these, with nothing between them: they do not go from one to the next.
    Each([Color32; PARTS], usize),
}

/// As many colours beside one another as a dot can have.
const PARTS: usize = crate::carbon::MARKS;

impl From<Color32> for Swatch {
    fn from(c: Color32) -> Swatch {
        Swatch::One(c)
    }
}

impl Swatch {
    /// Of some colours: every one of them, or as many as there is room for, evenly from the first to
    /// the last. None if there are none.
    pub fn each(colours: &[Color32]) -> Option<Swatch> {
        let n = colours.len().min(PARTS);
        let of = |i: usize| colours[i * (colours.len() - 1) / (n - 1).max(1)];
        match n {
            0 => None,
            1 => Some(Swatch::One(colours[0])),
            _ => Some(Swatch::Each(std::array::from_fn(|i| of(i.min(n - 1))), n)),
        }
    }

    /// Its colours, from the first to the last.
    pub fn colours(&self) -> &[Color32] {
        match self {
            Swatch::One(colour) => std::slice::from_ref(colour),
            Swatch::Many(colours) => colours,
            Swatch::Each(colours, n) => &colours[..*n],
        }
    }

    /// As a dot of radius `r`, its colours from left to right.
    pub fn dot(&self, p: &Painter, centre: egui::Pos2, r: f32) {
        self.turned_dot(p, centre, r, false);
    }

    /// The same beside a name that is written upwards, turned as that is: from the bottom up.
    pub fn upright_dot(&self, p: &Painter, centre: egui::Pos2, r: f32) {
        self.turned_dot(p, centre, r, true);
    }

    fn turned_dot(&self, p: &Painter, centre: egui::Pos2, r: f32, upright: bool) {
        const STEPS: u32 = 20;
        // From where to where on the way across each piece is, and what it is in there.
        let ink = |part: f32| along(self.colours(), part);
        let pieces: Vec<([f32; 2], Option<Color32>)> = match self {
            Swatch::One(c) => {
                p.circle_filled(centre, r, *c);
                return;
            }
            Swatch::Many(_) => vec![([0.0, 1.0], None)],
            Swatch::Each(colours, n) => {
                let end = |i: usize| i as f32 / *n as f32;
                let one = |(i, c): (usize, &Color32)| ([end(i), end(i + 1)], Some(*c));
                colours[..*n].iter().enumerate().map(one).collect()
            }
        };
        // Over the last pixel it goes out, as egui has the edge of a circle.
        let soft = 0.5 / p.pixels_per_point();
        let mut mesh = Mesh::default();
        for (ends, only) in pieces {
            let first = mesh.vertices.len() as u32;
            // As angles, for the edge to be round.
            let [from, to] = ends.map(|part| (1.0 - 2.0 * part).acos());
            let steps = (STEPS as f32 * (to - from) / std::f32::consts::PI).ceil().max(1.0) as u32;
            for i in 0..=steps {
                let (up, left) = (from + (to - from) * i as f32 / steps as f32).sin_cos();
                let ink = only.unwrap_or_else(|| ink((1.0 - left) / 2.0));
                let clear = Color32::TRANSPARENT;
                let edge = [(-up, r + soft, clear), (-up, r - soft, ink), (up, r - soft, ink)];
                for (up, reach, ink) in edge.into_iter().chain([(up, r + soft, clear)]) {
                    let to = if upright { vec2(up, left) } else { vec2(-left, up) };
                    mesh.colored_vertex(centre + reach * to, ink);
                }
                if i < steps {
                    for k in first + 4 * i..first + 4 * i + 3 {
                        mesh.add_triangle(k, k + 1, k + 4);
                        mesh.add_triangle(k + 1, k + 4, k + 5);
                    }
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
/// How wide the whole of a map is, of which a part can be picked: as wide as both fields and what is
/// between them.
const SLICE_W: f32 = 208.0;
/// How much there is of the colours that are not in the part of a slider that is picked.
pub(crate) const FAINT: f32 = 0.3;

/// What sets the colour map of a series, in a menu:
///
/// ```text
/// (•) One Color
/// Many Colors
/// ( ) ▒▒▒▒▓▓▓▓ Viridis
/// …
/// One Color, Light to Dark
/// …
/// --------------------
/// Colors
/// ░░[▒▒▒▒▓▓▓▓]░░░
/// [ ] Flip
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
            let one = carbon::radio_value(ui, &mut scheme, None, tr!("plots-one-color"));
            seen.push((tr!("plots-one-color").to_owned(), one.rect));
        });
    }
    for (heading, schemes) in Scheme::groups() {
        carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, heading)));
        for &s in schemes {
            carbon::in_menu(ui, |ui| {
                ui.horizontal(|ui| {
                    let button = carbon::radio_value(ui, &mut scheme, Some(s), "");
                    let (rect, piece) = ui.allocate_exact_size(PIECE, egui::Sense::click());
                    paint_ramp(ui.painter(), rect, &is.turned(s.ramp()), false);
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
    }
    if scheme != used.then_some(is.scheme) {
        map.scheme = scheme.unwrap_or(map.scheme);
        map.in_plot = if in_plot { scheme.is_some() } else { map.in_plot };
    }
    carbon::menu_divider(ui);
    ui.add_enabled_ui(used, |ui| carbon::in_menu(ui, |ui| colours(ui, app, key, &mut map, seen)));
    carbon::menu_divider(ui);
    range(ui, app, key, &mut map, used, seen);
    if map != is {
        acts.push(Action::SetColourMap(key, map));
    }
}

/// The part of a map that is used, on all of it, and whichever way round that is.
fn colours(
    ui: &mut Ui,
    app: &App,
    key: SeriesKey,
    map: &mut ColourMap,
    seen: &mut Vec<(String, Rect)>,
) {
    ui.label(carbon::key(ui, tr!("plots-colors")));
    let size = vec2(SLICE_W, crate::pane::TRACK_H);
    let (track, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let slider = Slider::new(Pixels::of(ui), track, false, ALL.map(f64::from));
    let track = slider.track;
    let id = egui::Id::unique(("part of the colour map", key));
    // It is held from frame to frame.
    let mut hold = ui.data(|d| d.get_temp::<Option<Hold>>(id)).flatten();
    let controls = app.settings.controls;
    let (response, moved) =
        slider.interact(ui, id, map.seen(map.part).map(f64::from), &mut hold, &controls);
    ui.data_mut(|d| d.insert_temp(id, hold));
    if let Some((moved, part)) = moved {
        map.part = map.seen(no_less(moved, part.map(|v| v as f32)));
    }
    response.hint(tr!("plots-colors.hint"));
    slider.paint_ground(ui);
    let (t, p) = (carbon::of(ui), ui.painter());
    let all = map.turned(map.scheme.ramp());
    paint_ramp(p, track, &all.map(|c| t.field_01.lerp_to_gamma(c, FAINT)), false);
    let part = map.seen(map.part).map(f64::from);
    let shows = p.with_clip_rect(slider.window(part).intersect(p.clip_rect()));
    paint_ramp(&shows, track, &all, false);
    slider.paint_on_colours(ui, part);
    seen.push((tr!("plots-colors").to_owned(), track));
    ui.add_space(6.0);
    let flip = carbon::checkbox(ui, &mut map.flipped, tr!("plots-flip"));
    seen.push((tr!("plots-flip").to_owned(), flip.rect));
    flip.hint(tr!("plots-flip.hint"));
}

/// A part of a map that is moved, with some of it left.
fn no_less(moved: Moved, [a, b]: [f32; 2]) -> [f32; 2] {
    match moved {
        _ if b - a >= LEAST => [a, b],
        Moved::Start => [(b - LEAST).max(0.0), b.max(LEAST)],
        Moved::End => [a.min(1.0 - LEAST), (a + LEAST).min(1.0)],
        Moved::Both => {
            let from = ((a + b - LEAST) / 2.0).clamp(0.0, 1.0 - LEAST);
            [from, from + LEAST]
        }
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
    let unit = crate::figure::unit_shown(app, key);
    let heading = if unit.is_empty() {
        tr!("plots-range").to_owned()
    } else {
        tr!("plots-range-in", unit = unit)
    };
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
                    let value = carbon::number(&mut set[n]).speed(speed).max_decimals(6);
                    let field = carbon::number_field(ui, egui::vec2(VALUE_W, 24.0), value);
                    seen.push((name.to_owned(), field.rect));
                    field.changed()
                };
                let mut changed = field(ui, 0, tr!("plots-range-from"));
                ui.label(tr!("plots-range-to"));
                changed |= field(ui, 1, tr!("plots-range-until"));
                if let (true, [Some(a), Some(b)]) = (changed, set.map(|v| shows.back(v))) {
                    map.range = Some([a, b]);
                }
            })
        });
    });
    let reset = ui.add_enabled_ui(used && map.range.is_some(), |ui| {
        carbon::menu_item(ui, tr!("plots-whole-series"))
    });
    seen.push((tr!("plots-whole-series").to_owned(), reset.inner.rect));
    let hint = tr!("plots-whole-series.hint");
    if reset.inner.hint(hint).hint_disabled(hint).clicked() {
        map.range = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_has_all_of_its_colours() {
        for scheme in Scheme::ALL {
            let (all, ramp) = (scheme.colours(), scheme.ramp());
            assert_eq!([ramp[0], ramp[COLOURS - 1]], [all[0], all[all.len() - 1]], "{scheme:?}");
        }
        let viridis = Scheme::Viridis.ramp();
        assert_eq!([viridis[0], viridis[COLOURS - 1]], [hex(0x440154), hex(0xfde725)]);
    }

    #[test]
    fn a_dot_has_each_colour_there_is() {
        let inks: Vec<Color32> = (0..50).map(|i| Color32::from_rgb(5 * i, 0, 0)).collect();
        assert_eq!(Swatch::each(&[]), None);
        assert_eq!(Swatch::each(&inks[..1]), Some(Swatch::One(inks[0])));
        for n in [2, 3, PARTS] {
            assert_eq!(Swatch::each(&inks[..n]).unwrap().colours(), &inks[..n]);
        }
        // Of more than there is room for as many as there is, from the first to the last.
        let some = Swatch::each(&inks).unwrap();
        assert_eq!(some.colours().len(), PARTS);
        assert_eq!([some.colours()[0], some.colours()[PARTS - 1]], [inks[0], inks[49]]);
        assert!(some.colours().windows(2).all(|w| w[0].r() < w[1].r()));
    }

    /// How far from black each colour of a map is.
    fn light(scheme: Scheme) -> Vec<f32> {
        scheme.ramp().iter().map(|c| contrast(*c, Color32::BLACK)).collect()
    }

    #[test]
    fn a_map_from_dark_to_bright_is_ever_brighter() {
        for scheme in [Scheme::Viridis, Scheme::Plasma, Scheme::Inferno] {
            let light = light(scheme);
            assert!(light.windows(2).all(|w| w[0] < w[1] + 0.02), "{scheme:?}: {light:?}");
            assert!(light[COLOURS - 1] > 10.0 * light[0], "{scheme:?}: {light:?}");
        }
    }

    #[test]
    fn one_hue_is_the_darker_the_more() {
        for scheme in [Scheme::Blue, Scheme::Purple, Scheme::Cyan, Scheme::Teal] {
            let light = light(scheme);
            assert!(light.windows(2).all(|w| w[0] > w[1]), "{scheme:?}: {light:?}");
            assert!(light[0] > 10.0 * light[COLOURS - 1], "{scheme:?}: {light:?}");
        }
    }

    #[test]
    fn a_map_around_a_middle_is_the_darkest_at_its_ends() {
        for scheme in [Scheme::BlueRed, Scheme::RedCyan, Scheme::PurpleTeal] {
            let light = light(scheme);
            let (one, other) = light.split_at(COLOURS / 2);
            assert!(one.windows(2).all(|w| w[0] < w[1]), "{scheme:?}: {light:?}");
            assert!(other.windows(2).skip(1).all(|w| w[0] > w[1]), "{scheme:?}: {light:?}");
            assert!(other[0] > 17.0, "{scheme:?}: {light:?}");
        }
    }

    #[test]
    fn a_part_of_a_map_is_used_and_either_way_round() {
        let map = ColourMap { part: [0.25, 0.75], ..ColourMap::default() };
        let (all, part) = (map.scheme.ramp(), map.ramp());
        assert_eq!([part[0], part[8], part[16]], [all[4], all[8], all[12]]);
        // Flipped it has the same colours, and so it is picked at the other side.
        let map = ColourMap { part: [0.0, 0.25], flipped: true, ..map };
        let turned = map.ramp();
        assert_eq!([turned[0], turned[16]], [all[4], all[0]]);
        assert_eq!(map.seen(map.part), [0.75, 1.0]);
        assert_eq!(map.seen(map.seen(map.part)), map.part);
        // It is never so little that all of it is one colour.
        for moved in [Moved::Start, Moved::End, Moved::Both] {
            for [a, b] in [[0.5, 0.5], [0.0, 0.0], [1.0, 1.0], [0.2, 0.21]] {
                let [from, to] = no_less(moved, [a, b]);
                assert!((to - from - LEAST).abs() < 1e-6, "{moved:?} {a} {b}: {from} {to}");
                assert!(from >= 0.0 && to <= 1.0, "{moved:?} {a} {b}: {from} {to}");
            }
            assert_eq!(no_less(moved, [0.2, 0.6]), [0.2, 0.6]);
        }
    }

    #[test]
    fn each_is_in_the_menu_once() {
        let listed: Vec<Scheme> =
            Scheme::groups().iter().flat_map(|(_, schemes)| schemes.iter().copied()).collect();
        assert_eq!(listed, Scheme::ALL);
        // What is drawn of one is found by its number.
        assert!(Scheme::ALL.iter().enumerate().all(|(i, s)| *s as usize == i));
    }

    #[test]
    fn what_is_on_a_colour_is_read_on_it() {
        assert_eq!(on_top_of(Color32::WHITE), Color32::BLACK);
        assert_eq!(on_top_of(Color32::BLACK), Color32::WHITE);
        for scheme in Scheme::ALL {
            for c in scheme.ramp() {
                assert!(contrast(on_top_of(c), c) >= 4.5, "{scheme:?} {c:?}");
            }
        }
    }

    #[test]
    fn a_value_has_the_colour_at_its_place_in_the_range() {
        let ramp = &Scheme::Viridis.ramp();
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
