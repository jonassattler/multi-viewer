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

    pub fn label(self) -> &'static str {
        match self {
            Theme::System => "System",
            Theme::Light => "Light",
            Theme::Dark => "Dark",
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
    /// Which [`Settings::updated`] last saw them; 0 in those from before there was one.
    #[serde(default)]
    pub version: u32,
    pub theme: Theme,
    pub line_mode: LineMode,
    /// Lines feathered by egui (smooth edges) rather than plotcore's triangles.
    pub antialias: bool,
    /// The palette plotted series take their colours from: Carbon's, or one of plotcore's.
    pub palette: String,
    /// When one plot's time window moves, the others fit their y to what they now show;
    /// off, they keep their y. Their time follows either way, and the plot under the
    /// pointer never refits.
    pub auto_fit_other: bool,
    /// Times as seconds, with their unit; off, as a clock, `h:mm:ss.fraction`.
    pub only_seconds: bool,
    /// Every plot has a cursor at the time of the one under the pointer, not only that one.
    pub multi_cursor: bool,
    /// Whether the cursors say the unit of a value too.
    pub units_in_readout: bool,
    /// The right panel is a bar with a button that opens it.
    pub info_collapsed: bool,
    /// What is over the whole application, from the Watermarking dialog.
    pub watermark: crate::watermark::Watermark,
    /// The Units menu: which quantities convert to which units.
    pub units: crate::units::UnitsSettings,
    /// The Controls dialog: the keys held with the mouse, and the wheel.
    pub controls: crate::controls::Controls,
    /// The Post Processing dialog: the Python that runs the scripts, and their folder.
    pub post: crate::post::PostSettings,
    /// What the Export window was set to.
    pub export: crate::export::Choices,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: VERSION,
            theme: Theme::System,
            line_mode: LineMode::default(),
            antialias: true,
            palette: DEFAULT_PALETTE.to_owned(),
            auto_fit_other: true,
            only_seconds: false,
            multi_cursor: false,
            units_in_readout: true,
            info_collapsed: false,
            watermark: crate::watermark::Watermark::default(),
            units: crate::units::UnitsSettings::default(),
            controls: crate::controls::Controls::default(),
            post: crate::post::PostSettings::default(),
            export: crate::export::Choices::default(),
        }
    }
}

impl Settings {
    /// Settings of an earlier run as this version has them.
    pub fn updated(mut self) -> Settings {
        // plotcore's `safe` was the default before Carbon's palette was, and is in every
        // settings file from then, chosen or not.
        if self.version < 1 && self.palette == "safe" {
            self.palette = DEFAULT_PALETTE.to_owned();
        }
        self.version = VERSION;
        self
    }
}

/// What [`Settings::updated`] makes of older settings.
const VERSION: u32 = 1;

/// Carbon's categorical palette ([`crate::carbon::CATEGORICAL`]).
pub const DEFAULT_PALETTE: &str = "carbon";

/// Where eframe keeps them.
pub const KEY: &str = "multi-viewer settings";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip_and_fill_in_what_is_missing() {
        let python = r"C:\Users\me\.venv".to_owned();
        let s = Settings {
            antialias: false,
            palette: "tol muted".into(),
            post: crate::post::PostSettings { python, folder: "/home/me/my scripts".into() },
            ..Settings::default()
        };
        let text = ron::to_string(&s).unwrap();
        assert_eq!(ron::from_str::<Settings>(&text).unwrap(), s);
        let old: Settings = ron::from_str("(antialias: false)").unwrap();
        assert_eq!(old.palette, DEFAULT_PALETTE);
        assert!(!old.antialias);
        assert!(old.auto_fit_other, "Auto Fit Other is on unless turned off");
        // A settings file from before the Units menu gains one with nothing converting.
        assert_eq!(old.units, crate::units::UnitsSettings::default());
        // ...and one from before the Controls dialog the keys there were.
        assert_eq!(old.controls, crate::controls::Controls::default());
        // ...and one from before the scripts the usual Python and folder.
        assert_eq!(old.post, crate::post::PostSettings::default());
        // ...and one from before the watermark none, with one ready to be switched on.
        assert_eq!(old.watermark, crate::watermark::Watermark::default());
    }

    #[test]
    fn the_old_default_palette_gives_way_to_the_new_once() {
        // As 0.3.0 wrote them.
        let old: Settings = ron::from_str("(palette: \"safe\", antialias: true)").unwrap();
        assert_eq!(old.version, 0);
        let now = old.updated();
        assert_eq!((now.palette.as_str(), now.version), (DEFAULT_PALETTE, VERSION));
        // Another palette was chosen, and so is `safe` from now on.
        let other: Settings = ron::from_str("(palette: \"okabe-ito\")").unwrap();
        assert_eq!(other.updated().palette, "okabe-ito");
        let text = ron::to_string(&Settings { palette: "safe".into(), ..now }).unwrap();
        assert_eq!(ron::from_str::<Settings>(&text).unwrap().updated().palette, "safe");
    }

    #[test]
    fn the_default_palette_is_one_there_is() {
        let names = crate::app::palette_names();
        assert_eq!(names.first().map(String::as_str), Some(DEFAULT_PALETTE));
        let [light, dark] = [false, true].map(|dark| crate::app::palette(DEFAULT_PALETTE, dark));
        assert_eq!((light.len(), dark.len()), (14, 14));
        assert_ne!(light, dark);
    }
}
