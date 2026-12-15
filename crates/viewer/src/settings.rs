//! What the Options menu sets: the theme and how plots are drawn. Kept between runs.

use serde::{Deserialize, Serialize};

/// Light, dark, or whatever the system is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

    /// The one after this, for the button that cycles through them.
    pub fn next(self) -> Theme {
        match self {
            Theme::System => Theme::Light,
            Theme::Light => Theme::Dark,
            Theme::Dark => Theme::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Theme::System => "System",
            Theme::Light => "Light",
            Theme::Dark => "Dark",
        }
    }

    /// Carbon's icon for it: a screen for the system's, the sun, the moon asleep.
    pub fn icon(self) -> crate::carbon::Icon {
        use crate::carbon::Icon;
        match self {
            Theme::System => Icon::Screen,
            Theme::Light => Icon::Light,
            Theme::Dark => Icon::Asleep,
        }
    }

    pub fn preference(self) -> egui::ThemePreference {
        match self {
            Theme::System => egui::ThemePreference::System,
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark => egui::ThemePreference::Dark,
        }
    }
}

/// How plotcore draws a line where it has more samples than pixels (its `drawing`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineMode {
    Stroke,
    Bars,
    /// plotcore asks each pixel column which of the two it is; best on long, noisy series.
    #[default]
    Adaptive,
}

impl LineMode {
    pub const ALL: [LineMode; 3] = [LineMode::Adaptive, LineMode::Stroke, LineMode::Bars];

    /// plotcore's name for it.
    pub fn name(self) -> &'static str {
        match self {
            LineMode::Stroke => "stroke",
            LineMode::Bars => "bars",
            LineMode::Adaptive => "adaptive",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LineMode::Stroke => "Line",
            LineMode::Bars => "Bars",
            LineMode::Adaptive => "Adaptive",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            LineMode::Stroke => {
                "A line through the extremes of each pixel column: smooth, but a dense band \
                 shows slits"
            }
            LineMode::Bars => {
                "One bar per pixel column, from its smallest to its largest value: a dense \
                 band is solid, a slow line looks stepped"
            }
            LineMode::Adaptive => {
                "Bars where the samples fill their columns, a line elsewhere: the closest to \
                 drawing every sample"
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    pub line_mode: LineMode,
    /// Lines feathered by egui (smooth edges) rather than plotcore's triangles.
    pub antialias: bool,
    /// The plotcore palette plotted series take their colours from.
    pub palette: String,
    /// When one plot's time window moves, the others fit their y to what they now show;
    /// off, they keep their y. Their time follows either way, and the plot under the
    /// pointer never refits.
    pub auto_fit_other: bool,
    /// The Units menu: which quantities convert to which units.
    pub units: crate::units::UnitsSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: Theme::System,
            line_mode: LineMode::default(),
            antialias: true,
            palette: DEFAULT_PALETTE.to_owned(),
            auto_fit_other: true,
            units: crate::units::UnitsSettings::default(),
        }
    }
}

/// plotcore's palette solved for dark and light grounds and for colour-blind readers.
pub const DEFAULT_PALETTE: &str = "safe";

/// Where eframe keeps them.
pub const KEY: &str = "multi-viewer settings";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_theme_button_cycles_through_all_three() {
        let mut t = Theme::System;
        let mut seen = Vec::new();
        for _ in 0..3 {
            seen.push(t);
            t = t.next();
        }
        assert_eq!(t, Theme::System);
        assert_eq!(seen, Theme::ALL);
    }

    #[test]
    fn settings_survive_a_round_trip_and_fill_in_what_is_missing() {
        let s = Settings { antialias: false, palette: "tol muted".into(), ..Settings::default() };
        let text = ron::to_string(&s).unwrap();
        assert_eq!(ron::from_str::<Settings>(&text).unwrap(), s);
        let old: Settings = ron::from_str("(antialias: false)").unwrap();
        assert_eq!(old.palette, DEFAULT_PALETTE);
        assert!(!old.antialias);
        assert!(old.auto_fit_other, "Auto Fit Other is on unless turned off");
        // A settings file from before the Units menu gains one with nothing converting.
        assert_eq!(old.units, crate::units::UnitsSettings::default());
    }

    #[test]
    fn the_default_palette_is_one_plotcore_has() {
        assert!(plotcore::palette_names().iter().any(|n| n == DEFAULT_PALETTE));
    }
}
