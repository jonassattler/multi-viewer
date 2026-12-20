//! What is around the three panels: the header at the top -- Carbon's UI shell header, Gray
//! 100 in either theme, which is the window's title bar too -- the window's edges, the status
//! line at the bottom, and the badges that tell file formats apart.

use std::path::PathBuf;

use egui::{CornerRadius, Rect, RichText, Sense, Ui, Vec2, ViewportCommand};

use crate::app::{Action, App, SeriesData};
use crate::carbon::{self, Checkbox, Hint, Icon, Severity, Tag, Tokens};
use crate::controls;
use crate::export::ui::legend_fields;
use crate::files::{name_of, FileKind, Status};
use crate::geo::Tab;
use crate::names::Name;
use crate::settings::{LineMode, Recent, Theme};
use crate::text;
use crate::units;
use crate::watermark::{self, Watermark};

/// The header: the product's name, Open…, Recent and Options at the left, the tabs in the middle,
/// the window's own buttons at the right. The window has no title bar but this: dragged by what is free of it, it moves
/// the window, and a double click there maximises it, as a window manager has it.
pub fn top_bar(ui: &mut Ui, app: &mut App) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let bar = ui.max_rect();
    // Under the items, which are added after it and take their own clicks.
    let free = ui.interact(bar, egui::Id::unique("title bar"), Sense::click_and_drag());
    let maximised = ui.input(|i| i.viewport().maximized.unwrap_or(false));
    if free.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if free.double_clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximised));
    }
    let mut buttons = [Rect::NOTHING; 3];
    let mut left = bar.left();
    ui.horizontal(|ui| {
        carbon::header_name(ui, "multi-viewer");
        if carbon::header_item(ui, "Open…", false)
            .hint("Open MDF, RPC III, Parquet or HDF5 files (Ctrl+O)")
            .clicked()
        {
            app.act(Action::OpenDialog);
        }
        let recent = recent_menu(ui, app);
        options_menu(ui, app);
        app.chrome.recent = recent;
        left = ui.cursor().left();
        // From the right: close in the window's corner.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close = carbon::window_button(ui, Icon::Close, "Close", true);
            let (icon, label) =
                if maximised { (Icon::Popup, "Restore") } else { (Icon::Square, "Maximise") };
            let size = carbon::window_button(ui, icon, label, false);
            let minimise = carbon::window_button(ui, Icon::Subtract, "Minimise", false);
            buttons = [minimise.rect, size.rect, close.rect];
            let ctx = ui.ctx();
            if close.hint("Close").clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            if size.hint(label).clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximised));
            }
            if minimise.hint("Minimise").clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
        });
    });
    app.chrome.window_buttons = buttons;
    app.chrome.tabs = tabs(ui, app, bar.with_min_x(left).with_max_x(buttons[0].left()), bar);
}

/// The tabs, which say what the middle of the window shows: in the middle of the `bar`, or as near
/// to it as `free` has the room for them; without their names where it has not.
fn tabs(ui: &mut Ui, app: &mut App, free: Rect, bar: Rect) -> [Rect; 2] {
    let tabs = [
        (Tab::TimeSeries, Icon::ChartLine, carbon::header::TIME_SERIES, "Time Series"),
        (Tab::Geospatial, Icon::Map, carbon::header::GEOSPATIAL, "Geospatial"),
    ];
    let hints = ["The plots", "The plots, and a map of where they were recorded"];
    let widths = tabs.map(|(.., name)| carbon::header_tab_width(ui, Some(name)));
    /// What is left free beside them, to drag the window by.
    const APART: f32 = 8.0;
    let named = widths.iter().sum::<f32>() + 2.0 * APART <= free.width();
    let widths = if named { widths } else { [carbon::header_tab_width(ui, None); 2] };
    let all: f32 = widths.iter().sum();
    let most = (free.right() - APART - all).max(free.left());
    let mut x = (bar.center().x - all / 2.0).clamp((free.left() + APART).min(most), most).round();
    let mut rects = [Rect::NOTHING; 2];
    for (i, (tab, icon, colour, name)) in tabs.into_iter().enumerate() {
        let size = Vec2::new(widths[i], bar.height());
        let rect = Rect::from_min_size(egui::pos2(x, bar.top()), size);
        x += widths[i];
        rects[i] = rect;
        let open = app.geo.tab == tab;
        let response = carbon::header_tab(ui, rect, icon, colour, (name, named), open);
        let hint = if named { hints[i].to_owned() } else { format!("{name}: {}", hints[i]) };
        if response.hint(hint).clicked() && !open {
            app.act(Action::ShowTab(tab));
        }
    }
    rects
}

/// How far in from the window's edge a press resizes it, and along an edge from a corner.
const EDGE: f32 = 4.0;
const CORNER: f32 = 12.0;

/// Which way a press at `p` resizes a window that covers `window`, if it does.
fn resize_at(window: Rect, p: egui::Pos2) -> Option<egui::ResizeDirection> {
    use egui::ResizeDirection as D;
    if !window.contains(p) {
        return None;
    }
    let (l, r) = (p.x - window.left(), window.right() - p.x);
    let (t, b) = (p.y - window.top(), window.bottom() - p.y);
    if l.min(r).min(t).min(b) > EDGE {
        return None;
    }
    let (west, east) = (l <= CORNER, r <= CORNER);
    let (north, south) = (t <= CORNER, b <= CORNER);
    Some(match (north, south, west, east) {
        (true, _, true, _) => D::NorthWest,
        (true, _, _, true) => D::NorthEast,
        (_, true, true, _) => D::SouthWest,
        (_, true, _, true) => D::SouthEast,
        _ if t <= EDGE => D::North,
        _ if b <= EDGE => D::South,
        _ if l <= EDGE => D::West,
        _ => D::East,
    })
}

/// The window's edges, which a window manager would draw and resize it by: a line around it,
/// and a strip that takes the press. Drawn last, so that the strip is over the panels.
pub fn window_edges(ui: &mut Ui) {
    let fixed = ui.input(|i| {
        let v = i.viewport();
        v.maximized.unwrap_or(false) || v.fullscreen.unwrap_or(false)
    });
    if fixed {
        return;
    }
    let window = ui.ctx().content_rect();
    let line = egui::Stroke::new(1.0, carbon::of(ui).border_subtle_01);
    ui.painter().rect_stroke(window, CornerRadius::ZERO, line, egui::StrokeKind::Inside);
    let strips = [
        Rect::from_min_max(window.min, egui::pos2(window.right(), window.top() + EDGE)),
        Rect::from_min_max(egui::pos2(window.left(), window.bottom() - EDGE), window.max),
        Rect::from_min_max(window.min, egui::pos2(window.left() + EDGE, window.bottom())),
        Rect::from_min_max(egui::pos2(window.right() - EDGE, window.top()), window.max),
    ];
    for (i, strip) in strips.into_iter().enumerate() {
        let edge =
            ui.interact(strip, egui::Id::unique(("window edge", i)), Sense::click_and_drag());
        let at = ui.input(|i| i.pointer.press_origin().or(i.pointer.hover_pos()));
        let way = at.and_then(|p| resize_at(window, p));
        let Some(way) = way.filter(|_| edge.hovered() || edge.dragged()) else { continue };
        use egui::{CursorIcon as C, ResizeDirection as D};
        ui.ctx().set_cursor_icon(match way {
            D::North => C::ResizeNorth,
            D::South => C::ResizeSouth,
            D::East => C::ResizeEast,
            D::West => C::ResizeWest,
            D::NorthEast => C::ResizeNorthEast,
            D::NorthWest => C::ResizeNorthWest,
            D::SouthEast => C::ResizeSouthEast,
            D::SouthWest => C::ResizeSouthWest,
        });
        if edge.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(way));
        }
    }
}

/// A heading inside a menu: `label-01`, secondary.
fn menu_heading(ui: &mut Ui, text: &str) {
    carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, text)));
}

/// The files that were opened last, to open them again: each after the badge of its format. Where
/// the menu and what is in it is.
fn recent_menu(ui: &mut Ui, app: &mut App) -> RecentGeom {
    let button = carbon::header_item(ui, "Recent", true);
    let mut geom = RecentGeom { button: button.rect, files: Vec::new(), clear: None };
    let mut picked = None;
    carbon::menu(&button).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if app.settings.recent.is_empty() {
            carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, "No files were opened yet")));
            return;
        }
        let names = recent_names(&app.settings.recent);
        for (recent, name) in app.settings.recent.iter().zip(names) {
            /// Longer than that it is cut in the middle, or the menu is as wide as the window.
            const MOST: f32 = 420.0;
            let font = egui::TextStyle::Button.resolve(ui.style());
            let name = Name::plain(name).fitted(ui.ctx(), &font, MOST);
            let item = carbon::menu_icon_item(ui, name.text(), |ui, at| {
                paint_badge(ui, at, Some(recent.kind));
            });
            geom.files.push((recent.path.clone(), item.rect));
            let (_, format) = badge(Some(recent.kind));
            if item.hint(format!("{}\n{format}", recent.path.display())).clicked() {
                picked = Some(recent.path.clone());
                ui.close();
            }
        }
        carbon::menu_divider(ui);
        let clear = carbon::menu_item(ui, "Clear List");
        geom.clear = Some(clear.rect);
        if clear.hint("Forget these files here; they stay where they are").clicked() {
            app.act(Action::ForgetRecent);
            ui.close();
        }
    });
    if let Some(path) = picked {
        app.act(Action::Open(vec![path]));
    }
    geom
}

/// What files are called in a list: by their names, and those that share theirs with another in it
/// after the folder they are in.
fn recent_names(files: &[Recent]) -> Vec<String> {
    let names: Vec<String> = files.iter().map(|r| name_of(&r.path)).collect();
    let alone = |name: &String| names.iter().filter(|n| *n == name).count() == 1;
    let folder = |r: &Recent| r.path.parent().and_then(|p| p.file_name()).map(PathBuf::from);
    names
        .iter()
        .zip(files)
        .map(|(name, file)| match folder(file).filter(|_| !alone(name)) {
            Some(folder) => folder.join(name).display().to_string(),
            None => name.clone(),
        })
        .collect()
}

/// Where the Recent menu is, and what is in it while it is open.
#[derive(Clone, Debug)]
pub struct RecentGeom {
    pub button: Rect,
    pub files: Vec<(PathBuf, Rect)>,
    pub clear: Option<Rect>,
}

impl Default for RecentGeom {
    fn default() -> RecentGeom {
        RecentGeom { button: Rect::NOTHING, files: Vec::new(), clear: None }
    }
}

fn options_menu(ui: &mut Ui, app: &mut App) {
    let mut s = app.settings.clone();
    let starts = app
        .files
        .iter()
        .filter(|f| f.dataset.as_ref().is_some_and(|d| d.start_time_ns.is_some()))
        .count();
    let can = app.files.iter().filter(|f| f.has_can).count();
    let mut load_dbc = false;
    let mut open_units = false;
    let mut open_controls = false;
    let mut open_post = false;
    let mut open_maps = false;
    let mut open_watermark = false;
    let mut open_advanced = false;
    let mut open_about = false;
    let dark = app.dark;
    let align = &mut app.pane.align_starts;
    let response = carbon::header_item(ui, "Options", true);
    // Where this menu's own widgets were drawn: the self-test clicks by these.
    let mut last = Last { options: Some(response.rect), ..Default::default() };
    carbon::menu(&response).show(|ui| {
        ui.set_min_width(260.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        menu_heading(ui, "Theme");
        carbon::in_menu(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for t in Theme::ALL {
                    carbon::radio_value(ui, &mut s.theme, t, t.label());
                }
            });
        });
        carbon::menu_divider(ui);
        menu_heading(ui, "Time");
        carbon::in_menu(ui, |ui| {
            let seconds = carbon::checkbox(ui, &mut s.only_seconds, "Only Seconds");
            last.only_seconds = Some(seconds.rect);
            seconds.hint(
                "Write times as seconds, 3725.5 s. Off, they are written as a clock, \
                     1:02:05.5, and as seconds only under a minute, 5.25 s.",
            );
            ui.add_enabled(starts >= 2, Checkbox::new(align, "Align files by recording start"))
                .hint(
                    "Place each file's series at its recording's start time relative to \
                         the earliest file, rather than every file from 0",
                )
                .hint_disabled("Needs two or more files that know when they were recorded");
        });
        carbon::menu_divider(ui);
        load_dbc = ui
            .add_enabled_ui(can > 0, |ui| carbon::menu_item(ui, "Load DBC for all files…"))
            .inner
            .hint(format!(
                "Decode the CAN frames of every open file that holds them ({can}) with a \
                     DBC file. The DBC button beside a file in the list loads one for that \
                     file alone."
            ))
            .hint_disabled("No open file holds CAN frames")
            .clicked();
        if load_dbc {
            ui.close();
        }
        // A plain item, not a submenu: the table it opens holds dropdowns, and egui
        // closes a menu as soon as one of them is clicked. It opens a window instead.
        let units_item = carbon::menu_item(ui, "Units Menu")
            .hint("Quantities that convert of their own accord, and their units");
        last.units_item = Some(units_item.rect);
        open_units = units_item.clicked();
        if open_units {
            ui.close();
        }
        let controls_item = carbon::menu_item(ui, "Controls")
            .hint("What the mouse does on a plot, and the keys held with it");
        last.controls_item = Some(controls_item.rect);
        open_controls = controls_item.clicked();
        if open_controls {
            ui.close();
        }
        let post_item = carbon::menu_item(ui, "Post Processing")
            .hint("The Python that runs your post processing scripts, and where they are");
        last.post_item = Some(post_item.rect);
        open_post = post_item.clicked();
        if open_post {
            ui.close();
        }
        let maps_item = carbon::menu_item(ui, "Maps")
            .hint("The maps that can be under a path: add them, and take them away");
        last.maps_item = Some(maps_item.rect);
        open_maps = maps_item.clicked();
        if open_maps {
            ui.close();
        }
        let watermark_item = carbon::menu_item(ui, "Watermarking")
            .hint("A text or an image over the whole application, and lines under it");
        last.watermark_item = Some(watermark_item.rect);
        open_watermark = watermark_item.clicked();
        if open_watermark {
            ui.close();
        }
        let advanced_item = carbon::menu_item(ui, "Advanced")
            .hint("What channels are called in your files that are a time or a position");
        last.advanced_item = Some(advanced_item.rect);
        open_advanced = advanced_item.clicked();
        if open_advanced {
            ui.close();
        }
        carbon::in_menu(ui, |ui| {
            let on = carbon::checkbox(ui, &mut s.watermark.enabled, "Show watermark");
            last.watermark_on = Some(on.rect);
        });
        carbon::menu_divider(ui);
        let settings = carbon::submenu(ui, "Plot settings", None, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            carbon::in_menu(ui, |ui| {
                carbon::checkbox(ui, &mut s.auto_fit_other, "Auto Fit Other").hint(
                    "When a plot is zoomed or moved, the other plots fit their y axis to the \
                         time they now show. Off, they keep their y axis. Their time follows \
                         either way, and the plot under the pointer never refits.",
                )
            });
            carbon::in_menu(ui, |ui| {
                let units = carbon::checkbox(ui, &mut s.units_in_readout, "Show Units in Readout");
                last.units_in_readout = Some(units.rect);
                units.hint("Off, the cursors say values without their units");
            });
            carbon::menu_divider(ui);
            carbon::in_menu(ui, |ui| {
                const WIDTH: f32 = 152.0;
                carbon::on_layer(ui);
                last.legend = legend_fields(ui, &mut s.legend, WIDTH, true, &mut last.legend_list);
                ui.add_space(4.0);
            });
            carbon::menu_divider(ui);
            menu_heading(ui, "Lines");
            carbon::in_menu(ui, |ui| {
                for m in LineMode::ALL {
                    carbon::radio_value(ui, &mut s.line_mode, m, m.label()).hint(m.hint());
                }
            });
            carbon::menu_divider(ui);
            carbon::in_menu(ui, |ui| {
                carbon::checkbox(ui, &mut s.antialias, "Antialiasing").hint(
                    "Smooth edges, which egui feathers; off, plotcore's own triangles, \
                         sharper and a little cheaper with very many lines",
                )
            });
            carbon::menu_divider(ui);
            menu_heading(ui, "Colours");
            for name in crate::app::palette_names() {
                let colours = crate::app::palette(&name, dark);
                carbon::in_menu(ui, |ui| {
                    ui.horizontal(|ui| {
                        carbon::radio_value(ui, &mut s.palette, name.clone(), palette_label(&name));
                        let n = colours.len().min(10);
                        let (rect, _) = ui
                            .allocate_exact_size(egui::vec2(12.0 * n as f32, 12.0), Sense::hover());
                        for (i, c) in colours.iter().take(n).enumerate() {
                            let r = Rect::from_min_size(
                                rect.min + egui::vec2(12.0 * i as f32, 0.0),
                                egui::vec2(12.0, 12.0),
                            );
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::ZERO,
                                plotcore_egui::colour(*c),
                            );
                        }
                    })
                });
            }
        });
        last.plot_settings = Some(settings.rect);
        carbon::menu_divider(ui);
        let about_item = carbon::menu_item(ui, "About")
            .hint("The version, and the licenses of multi-viewer and of what it is made of");
        last.about_item = Some(about_item.rect);
        open_about = about_item.clicked();
        if open_about {
            ui.close();
        }
    });
    if s != app.settings {
        app.set_settings(s);
    }
    app.chrome = last;
    if open_units {
        app.units_draft = Some(app.settings.units.clone());
    }
    if open_controls {
        app.controls_draft = Some(app.settings.controls);
        app.controls_showing = crate::controls::Showing::default();
    }
    if open_post {
        app.act(Action::PostDialog);
    }
    if open_maps {
        app.act(Action::MapsDialog);
    }
    if open_watermark {
        // On, whatever it was: what is picked in the dialog is to be seen.
        app.watermark_draft = Some(Watermark { enabled: true, ..app.settings.watermark.clone() });
    }
    if open_advanced {
        app.advanced_draft = Some(crate::advanced::Draft::new(&app.settings.terms));
    }
    if open_about {
        app.about = true;
    }
    if load_dbc {
        app.act(Action::DbcDialogAll);
    }
}

/// Where the Options menu drew its own widgets last frame. The self-test drives the Units
/// menu through egui headless, and can only click where something is: these are its coordinates.
#[derive(Clone, Debug)]
pub struct Last {
    /// The Options button in the header.
    pub options: Option<egui::Rect>,
    /// The tabs in its middle: Time Series and Geospatial.
    pub tabs: [Rect; 2],
    /// Minimise, maximise and close, at the header's right.
    pub window_buttons: [Rect; 3],
    /// What files held over the window can be dropped on, while there are any.
    pub drop: Option<Rect>,
    /// Options ▸ Time ▸ Only Seconds.
    pub only_seconds: Option<egui::Rect>,
    /// The "Plot settings" item, and in its menu the box "Show Units in Readout".
    pub plot_settings: Option<egui::Rect>,
    pub units_in_readout: Option<egui::Rect>,
    /// In that menu what legends say, of the file and of the series, and the entries of the list
    /// that is open.
    pub legend: [Rect; 2],
    pub legend_list: Vec<(String, Rect)>,
    /// The Recent menu.
    pub recent: RecentGeom,
    /// The "Units Menu" item of the open menu, and the table it opens.
    pub units_item: Option<egui::Rect>,
    pub units: Option<units::MenuGeom>,
    /// The "Controls" item, and the dialog it opens.
    pub controls_item: Option<egui::Rect>,
    pub controls: Option<controls::Geom>,
    /// The "Post Processing" item; its dialog is in [`crate::post::ui::Last`].
    pub post_item: Option<egui::Rect>,
    /// The "Maps" item; its dialog is in [`crate::geo::maps::Maps::last`].
    pub maps_item: Option<egui::Rect>,
    /// The "Watermarking" item, the dialog it opens, and the box that switches it.
    pub watermark_item: Option<egui::Rect>,
    pub watermark: Option<watermark::Geom>,
    pub watermark_on: Option<egui::Rect>,
    /// The "Advanced" item, and the dialog it opens.
    pub advanced_item: Option<egui::Rect>,
    pub advanced: Option<crate::advanced::Geom>,
    /// The "About" item, and the dialog it opens.
    pub about_item: Option<egui::Rect>,
    pub about: Option<crate::about::Geom>,
    /// The Export window.
    pub export: Option<crate::export::ui::Geom>,
}

impl Default for Last {
    fn default() -> Last {
        Last {
            options: None,
            tabs: [Rect::NOTHING; 2],
            window_buttons: [Rect::NOTHING; 3],
            drop: None,
            only_seconds: None,
            plot_settings: None,
            units_in_readout: None,
            legend: [Rect::NOTHING; 2],
            legend_list: Vec::new(),
            recent: RecentGeom::default(),
            units_item: None,
            units: None,
            controls_item: None,
            controls: None,
            post_item: None,
            maps_item: None,
            watermark_item: None,
            watermark: None,
            watermark_on: None,
            advanced_item: None,
            advanced: None,
            about_item: None,
            about: None,
            export: None,
        }
    }
}

/// A palette's name as a person writes it: `tol muted` is Tol muted, `safe` is
/// Safe (colour-blind).
fn palette_label(name: &str) -> String {
    match name {
        "safe" => "Safe (colour-blind, both themes)".to_owned(),
        "carbon" => "Carbon (default)".to_owned(),
        "okabe-ito" => "Okabe-Ito".to_owned(),
        _ => {
            let mut c = name.chars();
            c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
        }
    }
}

/// The × that closes or removes something: Carbon's close icon, red, as what it does cannot
/// be taken back.
pub fn close_button(ui: &mut Ui, rect: Rect, id: egui::Id, hint: &str) -> egui::Response {
    carbon::danger_icon_button_at(ui, rect, id, Icon::Close).hint(hint)
}

/// A notice's icon and text, in a line.
fn notice(ui: &mut Ui, text: &str, error: bool, t: &Tokens) {
    let severity = if error { Severity::Error } else { Severity::Info };
    let (colour, icon, inner) = severity.look(t);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        carbon::paint_filled(ui.painter(), r, icon, colour, inner);
        ui.label(RichText::new(text).size(carbon::LABEL).color(t.text_primary));
    });
}

pub fn status_bar(ui: &mut Ui, app: &mut App) {
    let t = carbon::of(ui);
    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let busy = app.jobs.loud();
        let opening: Vec<String> = app
            .files
            .iter()
            .filter(|f| matches!(f.status, Status::Opening | Status::Loading) || f.dbc_busy)
            .map(|f| f.name())
            .collect();
        let found: usize = app
            .files
            .iter()
            .filter(|f| f.status == Status::Opening)
            .map(|f| f.progress.found())
            .sum();
        let reading = app.data.values().filter(|d| matches!(d, SeriesData::Loading)).count();
        let running = app.python_does();
        let maps = app.maps.says();
        if busy > 0 {
            ui.add(carbon::spinner(ui, 12.0));
            let text = match &running {
                _ if !opening.is_empty() => {
                    let found = match found {
                        0 => String::new(),
                        n => format!(" {n} datasets so far"),
                    };
                    format!("Reading {}…{found}", opening.join(", "))
                }
                Some(text) => text.clone(),
                None if maps.is_some() => maps.unwrap_or_default(),
                None if reading == 1 => "Reading a time series…".to_owned(),
                None if reading > 1 => format!("Reading {reading} time series…"),
                None if app.export.doing.is_some() => {
                    app.export.doing.unwrap_or_default().to_owned()
                }
                None => "Reading…".to_owned(),
            };
            ui.label(RichText::new(text).size(carbon::LABEL).color(t.text_secondary));
            if running.is_some() {
                // A link: a button is as tall as this line, and would move the plots.
                let stop = ui.link(RichText::new("Stop").size(carbon::LABEL));
                app.post.last.stop = Some(stop.rect);
                if stop.hint("Stop the post processing script that runs").clicked() {
                    app.act(Action::StopScripts);
                }
            }
            ui.add_space(12.0);
        }
        if let Some(last) = app.notices.last().cloned() {
            ui.scope(|ui| notice(ui, &last.text, last.error, t)).response.hint_ui(|ui| {
                for n in app.notices.iter().rev().take(20) {
                    notice(ui, &n.text, n.error, t);
                }
            });
            if carbon::icon_button(ui, Icon::Close, 20.0).hint("Dismiss").clicked() {
                app.notices.clear();
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let made = app.post.results.iter().filter_map(|d| d.handle.as_ref());
            let cached: usize = app
                .files
                .iter()
                .filter_map(|f| f.handle.as_ref())
                .chain(made)
                .map(|h| h.cache_bytes())
                .sum();
            let counts = format!(
                "{} {} · {} plotted · {} cached",
                app.files.len(),
                if app.files.len() == 1 { "file" } else { "files" },
                app.pane.model.count(),
                text::bytes(cached as u64)
            );
            ui.label(carbon::numbers_in(&counts, carbon::LABEL, t.text_secondary))
                .hint("Samples read stay in memory until their file is closed");
        });
    });
}

/// The letter of a format's badge and the format's name.
pub fn badge(kind: Option<FileKind>) -> (&'static str, &'static str) {
    match kind {
        Some(FileKind::Mdf) => ("M", "MDF"),
        Some(FileKind::Rpc3) => ("R", "RPC III"),
        Some(FileKind::Parquet) => ("P", "Parquet"),
        Some(FileKind::Hdf5) => ("H", "HDF5"),
        Some(FileKind::Other) => ("?", "other"),
        None => ("…", "not open yet"),
    }
}

/// The Carbon tag colour of a format's badge: each format its own, and none of them teal, which
/// is post processing's.
pub fn badge_tag(t: &Tokens, kind: Option<FileKind>) -> Tag {
    match kind {
        Some(FileKind::Mdf) => t.tag_blue,
        Some(FileKind::Rpc3) => t.tag_purple,
        Some(FileKind::Parquet) => t.tag_magenta,
        Some(FileKind::Hdf5) => t.tag_green,
        Some(FileKind::Other) | None => t.tag_gray,
    }
}

pub fn paint_badge(ui: &Ui, rect: Rect, kind: Option<FileKind>) {
    let tag = badge_tag(carbon::of(ui), kind);
    let (letter, _) = badge(kind);
    ui.painter().rect_filled(rect, CornerRadius::same(2), tag.background);
    let font = carbon::semibold(rect.height() * 0.7);
    carbon::paint_letter(ui.painter(), rect, letter, font, tag.text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_of_one_name_are_told_apart_by_their_folders() {
        let recent = |path: &[&str]| Recent { path: path.iter().collect(), kind: FileKind::Mdf };
        let files = [
            recent(&["data", "monday", "run.mf4"]),
            recent(&["data", "tuesday", "run.mf4"]),
            recent(&["data", "tuesday", "other.mf4"]),
        ];
        let folder = |name: &str| [name, "run.mf4"].iter().collect::<PathBuf>();
        let names = recent_names(&files).into_iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(names, [folder("monday"), folder("tuesday"), "other.mf4".into()]);
        assert_eq!(recent_names(&files[1..]), ["run.mf4", "other.mf4"]);
    }

    use egui::{pos2, ResizeDirection as D};

    #[test]
    fn a_window_is_resized_by_its_edges_and_its_corners_only() {
        let w = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0));
        for (p, way) in [
            (pos2(1.0, 300.0), Some(D::West)),
            (pos2(799.0, 300.0), Some(D::East)),
            (pos2(400.0, 1.0), Some(D::North)),
            (pos2(400.0, 599.0), Some(D::South)),
            (pos2(1.0, 8.0), Some(D::NorthWest)),
            (pos2(792.0, 1.0), Some(D::NorthEast)),
            (pos2(8.0, 599.0), Some(D::SouthWest)),
            (pos2(799.0, 592.0), Some(D::SouthEast)),
            (pos2(8.0, 8.0), None),
            (pos2(400.0, 300.0), None),
            (pos2(-3.0, 300.0), None),
        ] {
            assert_eq!(resize_at(w, p), way, "{p:?}");
        }
    }
}
