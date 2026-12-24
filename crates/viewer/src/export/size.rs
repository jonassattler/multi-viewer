//! How large a picture is: in pixels, or on paper, where it has as many pixels as the resolution
//! of the print asks for. Its width and height are linked by an aspect ratio, unless that is free.

use serde::{Deserialize, Serialize};

use super::sheet::{Extent, MOST_PIXELS};
use crate::carbon;
use crate::tr;

/// Width to height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ratio {
    #[default]
    Wide,
    Four,
    Three,
    Square,
    Cinema,
    /// Width and height are set one by one.
    Free,
}

impl Ratio {
    pub const ALL: [Ratio; 6] =
        [Ratio::Wide, Ratio::Four, Ratio::Three, Ratio::Square, Ratio::Cinema, Ratio::Free];

    pub fn label(self) -> &'static str {
        match self {
            Ratio::Wide => "16:9",
            Ratio::Four => "4:3",
            Ratio::Three => "3:2",
            Ratio::Square => "1:1",
            Ratio::Cinema => "21:9",
            Ratio::Free => tr!("export-ratio-free"),
        }
    }

    fn value(self) -> Option<f64> {
        match self {
            Ratio::Wide => Some(16.0 / 9.0),
            Ratio::Four => Some(4.0 / 3.0),
            Ratio::Three => Some(3.0 / 2.0),
            Ratio::Square => Some(1.0),
            Ratio::Cinema => Some(21.0 / 9.0),
            Ratio::Free => None,
        }
    }

    /// The one two sides have, each written to a `step`.
    fn of([w, h]: [f64; 2], step: f64) -> Ratio {
        let near = |r: &Ratio| r.value().is_some_and(|r| ((w / r) - h).abs() <= step);
        Ratio::ALL.into_iter().find(near).unwrap_or(Ratio::Free)
    }
}

/// Two sides, the second of which follows the first, or the first the second.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sides {
    pub width: f64,
    pub height: f64,
    pub ratio: Ratio,
}

impl Sides {
    const fn new(width: f64, height: f64, ratio: Ratio) -> Sides {
        Sides { width, height, ratio }
    }

    /// Set the width, and with a fixed ratio the height.
    pub fn set_width(&mut self, width: f64, unit: Unit) {
        self.width = unit.round(width);
        if let Some(r) = self.ratio.value() {
            self.height = unit.round(self.width / r);
        }
    }

    /// Set the height, and with a fixed ratio the width.
    pub fn set_height(&mut self, height: f64, unit: Unit) {
        self.height = unit.round(height);
        if let Some(r) = self.ratio.value() {
            self.width = unit.round(self.height * r);
        }
    }

    /// Set the ratio: the width stays.
    pub fn set_ratio(&mut self, ratio: Ratio, unit: Unit) {
        self.ratio = ratio;
        self.set_width(self.width, unit);
    }

    /// Take both, and the ratio they have: free, if it is none there is a name for.
    pub fn set_both(&mut self, [width, height]: [f64; 2], unit: Unit) {
        let sides = [unit.round(width), unit.round(height)];
        *self = Sides::new(sides[0], sides[1], Ratio::of(sides, unit.step()));
    }

    fn are(&self, [width, height]: [f64; 2]) -> bool {
        (self.width, self.height) == (width, height)
    }
}

/// What a size is given in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    #[default]
    Pixels,
    Millimetres,
}

impl Unit {
    /// What a side is a whole number of.
    fn step(self) -> f64 {
        match self {
            Unit::Pixels => 1.0,
            Unit::Millimetres => 0.1,
        }
    }

    /// The least and the most a side may be.
    pub fn range(self) -> std::ops::RangeInclusive<f64> {
        match self {
            Unit::Pixels => 100.0..=20_000.0,
            Unit::Millimetres => 10.0..=2_000.0,
        }
    }

    fn round(self, v: f64) -> f64 {
        let range = self.range();
        let v = v.clamp(*range.start(), *range.end());
        // Tenths have no exact value: the nearest there is to each.
        match self {
            Unit::Pixels => v.round(),
            Unit::Millimetres => (v * 10.0).round() / 10.0,
        }
    }

    /// The sizes there are names for.
    pub fn presets(self) -> Vec<(&'static str, [f64; 2])> {
        match self {
            Unit::Pixels => vec![
                ("HD", [1280.0, 720.0]),
                ("Full HD", [1920.0, 1080.0]),
                ("1440p", [2560.0, 1440.0]),
                ("4K", [3840.0, 2160.0]),
            ],
            // A journal's one column and two, and a sheet of paper lying.
            Unit::Millimetres => vec![
                (tr!("export-one-column"), [89.0, 66.8]),
                (tr!("export-two-columns"), [183.0, 102.9]),
                ("A4", [297.0, 210.0]),
            ],
        }
    }
}

/// How large a picture is to be, in each of the two ways to say it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Size {
    pub unit: Unit,
    pub pixels: Sides,
    /// How large its texts and lines are, in percent of what suits its size in pixels.
    pub text: u8,
    pub paper: Sides,
    pub dpi: u32,
    /// How high its texts are on paper, in points.
    pub points: f32,
}

impl Default for Size {
    fn default() -> Size {
        Size {
            unit: Unit::Pixels,
            pixels: Sides::new(1920.0, 1080.0, Ratio::Wide),
            text: 100,
            paper: Sides::new(89.0, 66.8, Ratio::Four),
            dpi: 300,
            points: 8.0,
        }
    }
}

pub const TEXT: std::ops::RangeInclusive<u8> = 50..=200;
pub const DPI: std::ops::RangeInclusive<u32> = 50..=1200;
pub const POINTS: std::ops::RangeInclusive<f32> = 4.0..=24.0;

const MM_PER_INCH: f64 = 25.4;

impl Size {
    /// As it may be: what an earlier run or another version left can be anything.
    pub fn checked(mut self) -> Size {
        for (sides, unit, standard) in [
            (&mut self.pixels, Unit::Pixels, Size::default().pixels),
            (&mut self.paper, Unit::Millimetres, Size::default().paper),
        ] {
            if !sides.width.is_finite() || !sides.height.is_finite() {
                *sides = standard;
            }
            sides.width = unit.round(sides.width);
            sides.height = unit.round(sides.height);
        }
        self.text = self.text.clamp(*TEXT.start(), *TEXT.end());
        self.dpi = self.dpi.clamp(*DPI.start(), *DPI.end());
        let points = if self.points.is_finite() { self.points } else { Size::default().points };
        self.points = points.clamp(*POINTS.start(), *POINTS.end());
        self
    }

    pub fn sides(&self) -> &Sides {
        match self.unit {
            Unit::Pixels => &self.pixels,
            Unit::Millimetres => &self.paper,
        }
    }

    pub fn sides_mut(&mut self) -> &mut Sides {
        match self.unit {
            Unit::Pixels => &mut self.pixels,
            Unit::Millimetres => &mut self.paper,
        }
    }

    /// The name of the size it has, if it has one.
    pub fn preset(&self) -> Option<&'static str> {
        let mut presets = self.unit.presets().into_iter();
        presets.find(|(_, sides)| self.sides().are(*sides)).map(|(name, _)| name)
    }

    /// Whether it is that of some pixels on the screen.
    pub fn is(&self, pixels: [u32; 2]) -> bool {
        self.unit == Unit::Pixels && self.pixels.are(pixels.map(f64::from))
    }

    /// How many pixels the picture has.
    pub fn in_pixels(&self) -> [u32; 2] {
        let Sides { width, height, .. } = *self.sides();
        let per = match self.unit {
            Unit::Pixels => 1.0,
            Unit::Millimetres => f64::from(self.dpi) / MM_PER_INCH,
        };
        [width, height].map(|side| (side * per).round().max(1.0) as u32)
    }

    /// How many pixels one of the units it is laid out in has. A picture twice as large is the
    /// same one, only sharper; in one smaller than HD the texts are not made smaller with it.
    pub fn scale(&self) -> f32 {
        match self.unit {
            Unit::Pixels => {
                let [w, h] = self.in_pixels().map(|side| side as f32);
                let suits = (w / 1280.0).min(h / 720.0).max(1.0);
                suits * f32::from(self.text) / 100.0
            }
            // Its texts are as high as the window's labels in units, and some points on paper.
            Unit::Millimetres => self.points / carbon::LABEL * self.dpi as f32 / 72.0,
        }
    }

    pub fn extent(&self) -> Extent {
        match self.unit {
            Unit::Pixels => Extent::Pixels,
            Unit::Millimetres => Extent::Dpi(self.dpi as f32),
        }
    }
}

/// Whether a picture can have so many pixels.
pub fn fits([w, h]: [u32; 2]) -> bool {
    u64::from(w) * u64::from(h) <= MOST_PIXELS
}

/// The size some pixels have on paper, in millimetres.
pub fn on_paper(pixels: [u32; 2], dpi: f32) -> [f64; 2] {
    pixels.map(|p| f64::from(p) * MM_PER_INCH / f64::from(dpi))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_takes_the_other_along_unless_they_are_free() {
        let px = Unit::Pixels;
        let mut s = Size::default().pixels;
        s.set_width(1280.0, px);
        assert_eq!((s.width, s.height), (1280.0, 720.0));
        s.set_height(2160.0, px);
        assert_eq!((s.width, s.height), (3840.0, 2160.0));
        s.set_ratio(Ratio::Square, px);
        assert_eq!((s.width, s.height), (3840.0, 3840.0));
        s.set_ratio(Ratio::Free, px);
        s.set_width(1000.0, px);
        s.set_height(321.4, px);
        assert_eq!((s.width, s.height), (1000.0, 321.0));
        // Nothing is as small or as large as to be no picture.
        s.set_width(0.0, px);
        s.set_height(1e9, px);
        assert_eq!((s.width, s.height), (100.0, 20_000.0));
    }

    #[test]
    fn both_sides_at_once_have_the_ratio_they_have() {
        let mut s = Size::default().pixels;
        for (sides, ratio) in [
            ([1366.0, 768.0], Ratio::Wide),
            ([1440.0, 1080.0], Ratio::Four),
            ([2560.0, 1097.0], Ratio::Cinema),
            ([1500.0, 700.0], Ratio::Free),
        ] {
            s.set_both(sides, Unit::Pixels);
            assert_eq!(s.ratio, ratio, "{sides:?}");
            assert_eq!([s.width, s.height], sides, "a ratio that is near does not change them");
        }
    }

    #[test]
    fn a_size_that_is_typed_is_the_preset_it_is() {
        let mut size = Size::default();
        assert_eq!(size.preset(), Some("Full HD"));
        size.pixels.set_width(3840.0, Unit::Pixels);
        assert_eq!(size.preset(), Some("4K"));
        size.pixels.set_width(3841.0, Unit::Pixels);
        assert_eq!(size.preset(), None);
        // Each is of the ratio its sides are linked by, so that typing one of them is enough.
        for unit in [Unit::Pixels, Unit::Millimetres] {
            size.unit = unit;
            for (name, sides) in unit.presets() {
                size.sides_mut().set_both(sides, unit);
                assert_eq!(size.preset(), Some(name));
                let ratio = size.sides().ratio;
                assert_eq!(ratio == Ratio::Free, name == "A4", "{name}");
                size.sides_mut().set_width(sides[0], unit);
                assert_eq!(size.preset(), Some(name), "{:?}", size.sides());
            }
        }
    }

    #[test]
    fn a_larger_picture_is_the_same_one() {
        let mut size = Size::default();
        let units = |s: &Size| s.in_pixels().map(|p| p as f32 / s.scale());
        let full = units(&size);
        size.pixels.set_width(3840.0, Unit::Pixels);
        assert_eq!(units(&size), full);
        size.text = 200;
        assert_eq!(units(&size), full.map(|side| side / 2.0));
        // Small ones have readable texts.
        size = Size::default();
        size.pixels.set_width(640.0, Unit::Pixels);
        assert_eq!(size.scale(), 1.0);
    }

    #[test]
    fn on_paper_it_has_the_pixels_the_print_asks_for() {
        let mut size = Size { unit: Unit::Millimetres, ..Size::default() };
        size.paper.set_both([254.0, 127.0], Unit::Millimetres);
        assert_eq!(size.in_pixels(), [3000, 1500]);
        // 8 points are 8/72 of an inch, of 300 pixels.
        assert!((size.scale() * carbon::LABEL - 8.0 / 72.0 * 300.0).abs() < 1e-3);
        assert_eq!(on_paper([3000, 1500], 300.0), [254.0, 127.0]);
    }

    #[test]
    fn what_is_read_from_a_file_is_a_size() {
        let odd = Sides::new(f64::NAN, -3.0, Ratio::Free);
        let size = Size { pixels: odd, text: 0, dpi: 0, points: f32::NAN, ..Size::default() };
        let size = size.checked();
        assert_eq!(size.pixels, Size::default().pixels);
        assert_eq!((size.text, size.dpi, size.points), (50, 50, 8.0));
    }
}
