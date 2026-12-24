//! What the Options menu sets: the theme and how plots are drawn; and the files that were opened
//! last. Kept between runs.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::files::FileKind;
use crate::names::Legend;
use crate::tr;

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
            Theme::System => tr!("options-theme-system"),
            Theme::Light => tr!("options-theme-light"),
            Theme::Dark => tr!("options-theme-dark"),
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
            LineMode::Stroke => tr!("options-line-stroke"),
            LineMode::Bars => tr!("options-line-bars"),
            LineMode::Adaptive => tr!("options-line-adaptive"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            LineMode::Stroke => {
                tr!("options-line-stroke.hint")
            }
            LineMode::Bars => {
                tr!("options-line-bars.hint")
            }
            LineMode::Adaptive => {
                tr!("options-line-adaptive.hint")
            }
        }
    }
}

/// How wide the lines of plots are, in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LineWidths {
    /// One in a colour of its own.
    pub one: f32,
    /// One that has the colour of each of its values: in a thin line they are hard to tell apart.
    pub mapped: f32,
}

impl Default for LineWidths {
    fn default() -> LineWidths {
        LineWidths { one: 1.5, mapped: 2.5 }
    }
}

impl LineWidths {
    /// The thinnest and the widest there can be.
    pub const RANGE: std::ops::RangeInclusive<f32> = 0.25..=6.0;

    pub fn of(&self, mapped: bool) -> f32 {
        if mapped {
            self.mapped
        } else {
            self.one
        }
    }

    /// All of them so many times as wide.
    pub fn times(self, factor: f32) -> LineWidths {
        LineWidths { one: self.one * factor, mapped: self.mapped * factor }
    }

    /// As they may be, whatever was read.
    pub fn checked(self) -> LineWidths {
        let d = LineWidths::default();
        let may = |w: f32, d: f32| {
            let (least, most) = LineWidths::RANGE.into_inner();
            if w.is_finite() {
                w.clamp(least, most)
            } else {
                d
            }
        };
        LineWidths { one: may(self.one, d.one), mapped: may(self.mapped, d.mapped) }
    }
}

/// What the panel at the right of the window is, which its rail opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Side {
    /// None is open.
    None,
    /// What is selected, and what is set of it.
    #[default]
    Info,
    /// The chat with the AI.
    Chat,
}

/// A file that was opened, and what it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub path: PathBuf,
    pub kind: FileKind,
}

/// So many files are in the Recent menu.
pub const RECENT_MOST: usize = 10;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Which [`Settings::updated`] last saw them; 0 in those from before there was one.
    #[serde(default)]
    pub version: u32,
    pub theme: Theme,
    pub line_mode: LineMode,
    pub lines: LineWidths,
    /// A series of no more different values than this is drawn as a staircase; 0 for none.
    pub few_values: u32,
    /// Lines feathered by egui (smooth edges) rather than plotcore's triangles.
    pub antialias: bool,
    /// The palette plotted series take their colours from: Carbon's, or one of plotcore's.
    pub palette: String,
    /// When one plot's time window moves, the others fit their y to what they now show;
    /// off, they keep their y. Their time follows either way, and the plot under the
    /// pointer never refits.
    pub auto_fit_other: bool,
    /// The Language & Formatting dialog: the language, and how numbers are written.
    pub locale: crate::i18n::LocaleSettings,
    /// Times as seconds, with their unit; off, as a clock, `h:mm:ss.fraction`.
    pub only_seconds: bool,
    /// Every plot has a cursor at the time of the one under the pointer, not only that one.
    pub multi_cursor: bool,
    /// Whether the cursors say the unit of a value too.
    pub units_in_readout: bool,
    /// What the legends of plots say, over them and in their pictures.
    pub legend: Legend,
    /// Options > Table Settings: what KPIs are relative to is 100 %, and not 1.
    pub relative_percent: bool,
    /// The files that were opened last, the last one first.
    pub recent: Vec<Recent>,
    /// The panel that is open at the right.
    pub side: Side,
    /// What there was before that: whether it is none. Read from older settings alone.
    #[serde(skip_serializing)]
    pub info_collapsed: bool,
    /// How much of the height the map has over the plots, of 1.
    pub map_share: f32,
    /// The map under the paths, by its number in the library of maps.
    pub map: Option<i64>,
    /// And in what colours, if it has none of its own.
    pub map_colours: crate::geo::maps::Colours,
    /// What is over the whole application, from the Watermarking dialog.
    pub watermark: crate::watermark::Watermark,
    /// The Units menu: which quantities convert to which units.
    pub units: crate::units::UnitsSettings,
    /// The Controls dialog: the keys held with the mouse, and the wheel.
    pub controls: crate::controls::Controls,
    /// The Post Processing dialog: the Python that runs the scripts, and their folder.
    pub post: crate::post::PostSettings,
    /// The AI: where it is, what it may do unasked, and the folder of its files.
    pub ai: crate::ai::AiSettings,
    /// Options > Advanced: what a time and a position are called in the user's files.
    pub terms: crate::advanced::SearchTerms,
    /// Additional Options, over the list of files: whether a search finds a series by its alias
    /// too, not only by its name.
    pub search_aliases: bool,
    /// What the Export window was set to.
    pub export: crate::export::Choices,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: VERSION,
            theme: Theme::System,
            line_mode: LineMode::default(),
            lines: LineWidths::default(),
            few_values: 256,
            antialias: true,
            palette: DEFAULT_PALETTE.to_owned(),
            auto_fit_other: true,
            locale: crate::i18n::LocaleSettings::default(),
            only_seconds: false,
            multi_cursor: false,
            units_in_readout: true,
            legend: Legend::default(),
            relative_percent: false,
            recent: Vec::new(),
            side: Side::default(),
            info_collapsed: false,
            map_share: crate::geo::map::SHARE,
            map: None,
            map_colours: crate::geo::maps::Colours::default(),
            watermark: crate::watermark::Watermark::default(),
            units: crate::units::UnitsSettings::default(),
            controls: crate::controls::Controls::default(),
            post: crate::post::PostSettings::default(),
            ai: crate::ai::AiSettings::default(),
            terms: crate::advanced::SearchTerms::default(),
            search_aliases: true,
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
        // There was one panel at the right, which was open or not.
        if std::mem::take(&mut self.info_collapsed) && self.version < 2 {
            self.side = Side::None;
        }
        self.version = VERSION;
        self
    }

    /// A file was opened: the first of the Recent menu from now on.
    pub fn opened(&mut self, path: &Path, kind: FileKind) {
        self.recent.retain(|r| r.path != path);
        self.recent.insert(0, Recent { path: path.to_owned(), kind });
        self.recent.truncate(RECENT_MOST);
    }
}

/// What [`Settings::updated`] makes of older settings.
const VERSION: u32 = 2;

/// Carbon's categorical palette ([`crate::carbon::CATEGORICAL`]).
pub const DEFAULT_PALETTE: &str = "carbon";

/// Where eframe keeps them.
pub const KEY: &str = "multi-viewer settings";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::{FilePart, SeriesPart};

    #[test]
    fn settings_survive_a_round_trip_and_fill_in_what_is_missing() {
        let python = r"C:\Users\me\.venv".to_owned();
        let s = Settings {
            antialias: false,
            palette: "tol muted".into(),
            lines: LineWidths { one: 2.25, mapped: 4.0 },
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
        // ...and one from before lines had a width to be set the one they had.
        assert_eq!((old.lines.one, old.lines.mapped), (1.5, 2.5));
        // ...and one from before a staircase was for few values the number that are few.
        assert_eq!(old.few_values, 256);
        // ...and one from before the scripts the usual Python and folder.
        assert_eq!(old.post, crate::post::PostSettings::default());
        // ...and one from before the watermark none, with one ready to be switched on.
        assert_eq!(old.watermark, crate::watermark::Watermark::default());
        // ...and one from before there were maps none under the paths.
        assert_eq!((old.map, old.map_colours), (None, crate::geo::maps::Colours::Viewer));
        // ...and one from before aliases legends that say one where there is one, as they said
        // the name before.
        assert_eq!(old.legend, Legend { file: FilePart::None, series: SeriesPart::Alias });
        assert!(old.recent.is_empty());
    }

    #[test]
    fn the_panel_that_was_closed_before_there_were_two_stays_closed() {
        let of = |text: &str| ron::from_str::<Settings>(text).unwrap().updated();
        assert_eq!(of("(version: 1, info_collapsed: true)").side, Side::None);
        assert_eq!(of("(version: 1, info_collapsed: false)").side, Side::Info);
        assert_eq!(of("(version: 2, side: Chat)").side, Side::Chat);
        // It is not said twice: what was opened since stays open.
        let text = ron::to_string(&of("(version: 1, info_collapsed: true)")).unwrap();
        assert!(!text.contains("info_collapsed"));
        assert_eq!(of("(version: 2, side: Info, info_collapsed: true)").side, Side::Info);
    }

    #[test]
    fn a_line_is_no_wider_and_no_thinner_than_it_may_be() {
        let odd = LineWidths { one: f32::NAN, mapped: 99.0 };
        assert_eq!(odd.checked(), LineWidths { one: 1.5, mapped: 6.0 });
        let thin = LineWidths { one: 0.0, mapped: 1.0 };
        assert_eq!(thin.checked(), LineWidths { one: 0.25, mapped: 1.0 });
        assert_eq!(LineWidths::default().times(2.0), LineWidths { one: 3.0, mapped: 5.0 });
    }

    #[test]
    fn the_files_opened_last_are_kept_the_last_one_first() {
        let mut s = Settings::default();
        let path = |i: usize| PathBuf::from(format!("/data/run_{i}.h5"));
        for i in 0..RECENT_MOST + 3 {
            s.opened(&path(i), FileKind::Hdf5);
        }
        let there = |s: &Settings| s.recent.iter().map(|r| r.path.clone()).collect::<Vec<_>>();
        let last = RECENT_MOST + 2;
        assert_eq!(there(&s), (3..=last).rev().map(path).collect::<Vec<_>>());
        // One that was there already is not there twice, and what it is now is what counts.
        s.opened(&path(5), FileKind::Mdf);
        assert_eq!(s.recent.len(), RECENT_MOST);
        assert_eq!(s.recent[0], Recent { path: path(5), kind: FileKind::Mdf });
        assert_eq!(s.recent[1].path, path(last));
        let text = ron::to_string(&s).unwrap();
        assert_eq!(ron::from_str::<Settings>(&text).unwrap(), s);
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
