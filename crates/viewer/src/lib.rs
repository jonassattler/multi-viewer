//! multi-viewer as a library: the egui app, for the binary and for tests that drive it.
//!
//! - [`app`]: state, actions and the frame;
//! - [`tree`]: the left panel, [`pane`]: the plots, [`inspector`]: the details at the right,
//!   [`sides`]: how those and the chat share the window;
//! - [`ai`]: the assistant: the chat with it, and the tools it has;
//! - [`geo`]: where series were recorded: the map over the plots, and what asks for it;
//! - [`slider`]: the range slider the timeline is, and those of the map;
//! - [`layout`]: the plot stack as a model, [`search`]: wildcards;
//! - [`files`]: opened files and the jobs that read them, [`names`]: what files and series are
//!   called, by their aliases too;
//! - [`settings`]: what the Options menu sets, [`controls`]: what the mouse does on a plot,
//!   [`style`]: what a plot's Plot Options set, [`colourmap`]: the colours of values;
//! - [`export`]: plots as pictures, to copy and to save;
//! - [`post`]: series made from others by the user's Python scripts;
//! - [`watermark`]: what is over all of it, if it is to be, its text drawn by [`lettering`];
//! - [`units`]: quantities, the units to convert between, and their menus;
//! - `pixels`: what is drawn on the pixels of the screen, however that is scaled;
//! - [`carbon`]: IBM's Carbon Design System -- its colours, IBM Plex, its icons and controls;
//! - [`code`]: Python in colours;
//! - [`i18n`]: what the app says, in its languages, and how numbers are written,
//!   [`locale_settings`]: the dialog for both;
//! - [`about`]: the version, and the licences of what is in the executable;
//! - [`console`]: where what is printed goes on Windows;
//! - [`self_test`]: the headless walk behind `multi-viewer --self-test`.

pub mod about;
pub mod advanced;
pub mod ai;
pub mod analysis;
pub mod app;
pub mod carbon;
pub mod channels;
pub mod chrome;
pub mod code;
pub mod colourmap;
pub mod console;
pub mod controls;
pub mod crash;
pub mod cursor;
pub mod dialogs;
pub mod export;
pub mod figure;
pub mod files;
pub mod geo;
pub mod highlights;
pub mod i18n;
pub mod inspector;
pub mod kpi;
pub mod layout;
pub mod left_panel_settings;
pub mod lettering;
pub mod locale_settings;
pub mod names;
pub mod pane;
mod pixels;
pub mod plot_header;
pub mod plot_settings;
pub mod post;
mod same;
pub mod search;
pub mod self_test;
pub mod settings;
pub mod sides;
pub mod slider;
pub mod style;
pub mod tab;
pub mod text;
pub mod toasts;
pub mod tree;
pub mod typeahead;
pub mod units;
pub mod watermark;
#[cfg(target_os = "linux")]
pub mod wayland;
