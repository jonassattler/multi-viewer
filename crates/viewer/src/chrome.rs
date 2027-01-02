//! What is around the panels: the header at the top -- Carbon's UI shell header, Gray
//! 100 in either theme, which is the window's title bar too -- the window's edges, and the badges
//! that tell file formats apart.

use std::path::PathBuf;

use egui::{CornerRadius, LayerId, Order, Rect, Sense, Ui, Vec2, ViewportCommand};

use crate::app::{Action, App};
use crate::carbon::{self, Checkbox, Hint, Icon, Tag, Tokens};
use crate::controls;
use crate::files::{name_of, FileKind};
use crate::names::Name;
use crate::pixels::{self, Pixels};
use crate::plot_settings;
use crate::settings::{Recent, Theme};
use crate::tab::Tab;
use crate::tr;
use crate::units;
use crate::watermark::{self, Watermark};

/// The header: the product's name, Open…, Recent and Options at the left, the tabs in the middle,
/// the AI Chat and the window's own buttons at the right. The window has no title bar but this: dragged by what is
/// free of it, it moves the window, and a double click there maximises it, as a window manager has
/// it.
pub fn top_bar(ui: &mut Ui, app: &mut App) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let bar = ui.max_rect();
    // Under the items, which are added after it and take their own clicks.
    let free = ui.interact(bar, egui::Id::unique("title bar"), Sense::click_and_drag());
    let maximised = ui.input(|i| i.viewport().maximized.unwrap_or(false));
    if free.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        app.pointer_taken = true;
    }
    if free.double_clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximised));
    }
    let mut buttons = [Rect::NOTHING; 3];
    let mut left = bar.left();
    ui.horizontal(|ui| {
        carbon::header_name(ui, "multi-viewer");
        if carbon::header_item(ui, tr!("chrome-open"), false)
            .hint(tr!("chrome-open.hint"))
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
            let close = carbon::window_button(ui, Icon::Close, tr!("common-close"), true);
            let (icon, label) = if maximised {
                (Icon::Popup, tr!("chrome-window-restore"))
            } else {
                (Icon::Square, tr!("chrome-window-maximize"))
            };
            let size = carbon::window_button(ui, icon, label, false);
            let minimise =
                carbon::window_button(ui, Icon::Subtract, tr!("chrome-window-minimize"), false);
            buttons = [minimise.rect, size.rect, close.rect];
            let ctx = ui.ctx();
            if close.hint(tr!("common-close")).clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            if size.hint(label).clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximised));
            }
            if minimise.hint(tr!("chrome-window-minimize")).clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
        });
    });
    app.chrome.window_buttons = buttons;
    let free = bar.with_min_x(left).with_max_x(buttons[0].left() - APART);
    let chat = chat_button(ui, app, free);
    app.chrome.chat = Some(chat);
    app.chrome.tabs = tabs(ui, app, free.with_max_x(chat.left()), bar);
}

/// What is left free between the parts of the header, to drag the window by.
const APART: f32 = 8.0;

/// How wide the tabs are all together, with their names, and what is free beside them.
fn tabs_named(ui: &Ui) -> f32 {
    let widths = Tab::ALL.map(|tab| carbon::header_tab_width(ui, Some(tab.label())));
    widths.iter().sum::<f32>() + 2.0 * APART
}

/// What opens the AI Chat, and closes it, at the right end of what is `free`: over the panel that it
/// opens. It has its name where the tabs have theirs beside it. What goes on in the chat is seen on it
/// while that is closed. Where it is.
fn chat_button(ui: &mut Ui, app: &mut App, free: Rect) -> Rect {
    let name = tr!("ai-title");
    let wide = carbon::header_tab_width(ui, Some(name));
    let named = tabs_named(ui) + wide <= free.width();
    let width = if named { wide } else { carbon::header_tab_width(ui, None) };
    let rect = free.with_min_x((free.right() - width).round());
    let open = app.settings.chat_open;
    let waits = app.ai.at_work().filter(|_| !open);
    // The header is dark in either theme.
    let t = carbon::tokens(true);
    let dot = waits.map(|waits| if waits { t.support_warning } else { t.support_info });
    let response = carbon::header_toggle(ui, rect, Icon::AiLaunch, (name, named), open, dot);
    let hint = match (open, waits) {
        (true, _) => tr!("ai-close.hint"),
        (_, Some(true)) => tr!("chrome-chat-waits"),
        (_, Some(false)) => tr!("chrome-chat-works"),
        _ => tr!("chrome-chat"),
    };
    let hint = if named || open { hint.to_owned() } else { format!("{name}: {hint}") };
    if response.hint(hint).clicked() {
        app.act(Action::ShowChat(!open));
    }
    rect
}

/// The tabs, which say what the middle of the window shows: in the middle of the `bar`, or as near
/// to it as `free` has the room for them; without their names where it has not.
fn tabs(ui: &mut Ui, app: &mut App, free: Rect, bar: Rect) -> [Rect; Tab::ALL.len()] {
    let widths = Tab::ALL.map(|tab| carbon::header_tab_width(ui, Some(tab.label())));
    let named = tabs_named(ui) <= free.width();
    let widths = if named { widths } else { [carbon::header_tab_width(ui, None); Tab::ALL.len()] };
    let all: f32 = widths.iter().sum();
    let most = (free.right() - APART - all).max(free.left());
    let mut x = (bar.center().x - all / 2.0).clamp((free.left() + APART).min(most), most).round();
    let mut rects = [Rect::NOTHING; Tab::ALL.len()];
    for (i, tab) in Tab::ALL.into_iter().enumerate() {
        let size = Vec2::new(widths[i], bar.height());
        let rect = Rect::from_min_size(egui::pos2(x, bar.top()), size);
        x += widths[i];
        rects[i] = rect;
        let open = app.tab == tab;
        let name = (tab.label(), named);
        let response = carbon::header_tab(ui, rect, tab.icon(), tab.colour(), name, open);
        let hint = match named {
            true => tab.hint().to_owned(),
            false => format!("{}: {}", tab.label(), tab.hint()),
        };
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

/// Whether the window can be made larger by its edges: not where it fills the screen.
fn has_edges(ui: &Ui) -> bool {
    !ui.input(|i| {
        let v = i.viewport();
        v.maximized.unwrap_or(false) || v.fullscreen.unwrap_or(false)
    })
}

/// The frame around a window that has no decorations, on its outermost pixels: a line as wide and as
/// strong as Carbon's between surfaces that are to be told apart. Without it a window over another
/// one of the same colour has no end.
fn frame_of(window: Rect, pixels: Pixels) -> [Rect; 4] {
    let window = Rect::from_min_max(
        egui::pos2(pixels.at(window.left()), pixels.at(window.top())),
        egui::pos2(pixels.at(window.right()), pixels.at(window.bottom())),
    );
    let wide = pixels.wide(1.0);
    let between = window.shrink2(Vec2::new(0.0, wide));
    [
        window.with_max_y(window.top() + wide),
        window.with_min_y(window.bottom() - wide),
        between.with_max_x(window.left() + wide),
        between.with_min_x(window.right() - wide),
    ]
}

/// The window's edges, which a window manager would draw and resize it by: a line around it, and a
/// strip that takes the press. Last, so that they are over the panels, and the line over dialogs and
/// menus too.
pub fn window_edges(ui: &mut Ui, app: &mut App) {
    app.chrome.frame = None;
    if !has_edges(ui) {
        return;
    }
    let window = ui.ctx().content_rect();
    let frame = frame_of(window, Pixels::of(ui));
    // In a layer with no area in it, which is under no pointer.
    let layer = LayerId::new(Order::Tooltip, egui::Id::unique("window frame"));
    pixels::fill(&ui.ctx().layer_painter(layer), frame, carbon::of(ui).border_strong_01);
    app.chrome.frame = Some(frame);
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
            app.pointer_taken = true;
        }
    }
}

/// The window manager has moved or resized the window since the last frame, and for that it took the
/// pointer: who lets go of the button is told to it, and not to the window. To egui the button
/// would be held, and the header dragged, until the next click, which would do nothing but end
/// that. So it is let go of here, as soon as the pointer is taken; if it is said once more, as on
/// Windows, nothing comes of it.
pub fn let_go(ctx: &egui::Context, input: &mut egui::RawInput) {
    let (at, gone) = ctx.input(|i| (i.pointer.interact_pos(), i.pointer.latest_pos().is_none()));
    let release = egui::Event::PointerButton {
        pos: at.unwrap_or_default(),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    };
    // Where it was is not where it is, if it has left the window already.
    let gone = gone.then_some(egui::Event::PointerGone);
    input.events.splice(0..0, std::iter::once(release).chain(gone));
}

/// The files that were opened last, to open them again: each after the badge of its format. Where
/// the menu and what is in it is.
fn recent_menu(ui: &mut Ui, app: &mut App) -> RecentGeom {
    let button = carbon::header_item(ui, tr!("chrome-recent"), true);
    let mut geom = RecentGeom { button: button.rect, files: Vec::new(), clear: None };
    let mut picked = None;
    carbon::menu(&button).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if app.settings.recent.is_empty() {
            carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, tr!("chrome-recent-none"))));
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
        let clear = carbon::menu_danger_item(ui, tr!("chrome-recent-clear"));
        geom.clear = Some(clear.rect);
        if clear.hint(tr!("chrome-recent-clear.hint")).clicked() {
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

/// What a menu keeps to the edge of the window, its own padding with it.
const MENU_EDGE: f32 = 8.0;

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
    let mut open_plots = false;
    let mut open_left_panel = false;
    let mut open_tables = false;
    let mut open_locale = false;
    let align = &mut app.pane.align_starts;
    let response = carbon::header_item(ui, tr!("chrome-options"), true);
    // Where this menu's own widgets were drawn: the self-test clicks by these.
    let mut last = Last { options: Some(response.rect), ..Default::default() };
    // In a low window it is scrolled.
    let most = ui.ctx().content_rect().bottom() - response.rect.bottom() - 2.0 * MENU_EDGE;
    let menu = |ui: &mut Ui| {
        ui.set_min_width(260.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        carbon::menu_heading(ui, tr!("chrome-theme"));
        carbon::in_menu(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for t in Theme::ALL {
                    carbon::radio_value(ui, &mut s.theme, t, t.label());
                }
            });
        });
        carbon::menu_divider(ui);
        carbon::in_menu(ui, |ui| {
            ui.add_enabled(starts >= 2, Checkbox::new(align, tr!("chrome-align")))
                .hint(tr!("chrome-align.hint"))
                .hint_disabled(tr!("chrome-align.disabled"));
        });
        carbon::menu_divider(ui);
        let locale_item = carbon::menu_item(ui, tr!("options-locale"));
        // Its icon is what it is found by in a language that one cannot read.
        let end = locale_item.rect.right_center() - Vec2::new(carbon::MENU_INSET + 8.0, 0.0);
        let icon = Rect::from_center_size(end, Vec2::splat(16.0));
        carbon::paint_icon(ui.painter(), icon, Icon::Translate, carbon::of(ui).icon_secondary);
        let locale_item = locale_item.hint(tr!("options-locale.hint"));
        last.locale_item = Some(locale_item.rect);
        open_locale = locale_item.clicked();
        if open_locale {
            ui.close();
        }
        let left_item =
            carbon::menu_item(ui, tr!("chrome-left-panel")).hint(tr!("chrome-left-panel.hint"));
        last.left_panel_item = Some(left_item.rect);
        open_left_panel = left_item.clicked();
        if open_left_panel {
            ui.close();
        }
        let plots_item = carbon::menu_item(ui, tr!("chrome-plot-settings"))
            .hint(tr!("chrome-plot-settings.hint"));
        last.plot_settings_item = Some(plots_item.rect);
        open_plots = plots_item.clicked();
        if open_plots {
            ui.close();
        }
        let controls_item =
            carbon::menu_item(ui, tr!("chrome-controls")).hint(tr!("chrome-controls.hint"));
        last.controls_item = Some(controls_item.rect);
        open_controls = controls_item.clicked();
        if open_controls {
            ui.close();
        }
        let tables_item = carbon::menu_item(ui, tr!("chrome-table-settings"))
            .hint(tr!("chrome-table-settings.hint"));
        last.table_settings_item = Some(tables_item.rect);
        open_tables = tables_item.clicked();
        if open_tables {
            ui.close();
        }
        // A plain item, not a submenu: the table it opens holds dropdowns, and egui
        // closes a menu as soon as one of them is clicked. It opens a window instead.
        let units_item = carbon::menu_item(ui, tr!("chrome-units")).hint(tr!("chrome-units.hint"));
        last.units_item = Some(units_item.rect);
        open_units = units_item.clicked();
        if open_units {
            ui.close();
        }
        let maps_item =
            carbon::menu_item(ui, tr!("chrome-geo-settings")).hint(tr!("chrome-geo-settings.hint"));
        last.maps_item = Some(maps_item.rect);
        open_maps = maps_item.clicked();
        if open_maps {
            ui.close();
        }
        let post_item = carbon::menu_item(ui, tr!("chrome-post-settings"))
            .hint(tr!("chrome-post-settings.hint"));
        last.post_item = Some(post_item.rect);
        open_post = post_item.clicked();
        if open_post {
            ui.close();
        }
        let advanced_item =
            carbon::menu_item(ui, tr!("chrome-advanced")).hint(tr!("chrome-advanced.hint"));
        last.advanced_item = Some(advanced_item.rect);
        open_advanced = advanced_item.clicked();
        if open_advanced {
            ui.close();
        }
        carbon::menu_divider(ui);
        let watermark_item =
            carbon::menu_item(ui, tr!("chrome-watermark")).hint(tr!("chrome-watermark.hint"));
        last.watermark_item = Some(watermark_item.rect);
        open_watermark = watermark_item.clicked();
        if open_watermark {
            ui.close();
        }
        carbon::in_menu(ui, |ui| {
            let on = carbon::checkbox(ui, &mut s.watermark.enabled, tr!("chrome-watermark-show"));
            last.watermark_on = Some(on.rect);
        });
        carbon::menu_divider(ui);
        load_dbc = ui
            .add_enabled_ui(can > 0, |ui| carbon::menu_item(ui, tr!("chrome-load-dbc")))
            .inner
            .hint(tr!("chrome-load-dbc.hint", can = can))
            .hint_disabled(tr!("chrome-load-dbc.disabled"))
            .clicked();
        if load_dbc {
            ui.close();
        }
        carbon::menu_divider(ui);
        let about_item = carbon::menu_item(ui, tr!("chrome-about")).hint(tr!("chrome-about.hint"));
        last.about_item = Some(about_item.rect);
        open_about = about_item.clicked();
        if open_about {
            ui.close();
        }
    };
    carbon::menu(&response).show(|ui| {
        // egui has a menu no taller than 400 by itself.
        ui.set_max_height(most);
        egui::ScrollArea::vertical().show(ui, menu);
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
    if open_locale {
        app.locale_draft = Some(crate::locale_settings::Draft::new(&app.settings));
    }
    if open_tables {
        app.table_settings_draft = Some(app.settings.relative_percent);
    }
    if open_left_panel {
        app.left_panel_draft = Some(app.settings.left_panel);
    }
    if open_plots {
        app.plot_settings_draft = Some(plot_settings::Draft::new(&app.settings));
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
    pub tabs: [Rect; Tab::ALL.len()],
    /// What opens the AI Chat and closes it.
    pub chat: Option<Rect>,
    /// Minimise, maximise and close, at the header's right.
    pub window_buttons: [Rect; 3],
    /// The frame around the window, where there is one: above, below, left and right.
    pub frame: Option<[Rect; 4]>,
    /// What files held over the window can be dropped on, while there are any.
    pub drop: Option<Rect>,
    /// The "Language & Formatting" item, and the dialog it opens.
    pub locale_item: Option<egui::Rect>,
    pub locale: Option<crate::locale_settings::Geom>,
    pub left_panel_item: Option<egui::Rect>,
    pub left_panel_settings: Option<crate::left_panel_settings::Geom>,
    /// The "Plot Settings" item, and the dialog it opens.
    pub plot_settings_item: Option<egui::Rect>,
    pub plot_settings: Option<plot_settings::Geom>,
    pub table_settings_item: Option<egui::Rect>,
    pub table_settings: Option<crate::kpi::settings::Geom>,
    /// The Recent menu.
    pub recent: RecentGeom,
    /// The "Units Menu" item of the open menu, and the table it opens.
    pub units_item: Option<egui::Rect>,
    pub units: Option<units::MenuGeom>,
    /// The "Controls" item, and the dialog it opens.
    pub controls_item: Option<egui::Rect>,
    pub controls: Option<controls::Geom>,
    /// The button that goes on without the system's file dialog, while that is waited for.
    pub asks: Option<egui::Rect>,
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
            frame: None,
            options: None,
            tabs: [Rect::NOTHING; Tab::ALL.len()],
            chat: None,
            window_buttons: [Rect::NOTHING; 3],
            drop: None,
            locale_item: None,
            locale: None,
            left_panel_item: None,
            left_panel_settings: None,
            plot_settings_item: None,
            plot_settings: None,
            table_settings_item: None,
            table_settings: None,
            recent: RecentGeom::default(),
            units_item: None,
            asks: None,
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

/// The × that closes or removes something: Carbon's close icon, red, as what it does cannot
/// be taken back.
pub fn close_button(ui: &mut Ui, rect: Rect, id: egui::Id, hint: &str) -> egui::Response {
    carbon::danger_icon_button_at(ui, rect, id, Icon::Close).hint(hint)
}

/// The letter of a format's badge and the format's name.
pub fn badge(kind: Option<FileKind>) -> (&'static str, &'static str) {
    match kind {
        Some(FileKind::Mdf) => ("M", "MDF"),
        Some(FileKind::Rpc3) => ("R", "RPC III"),
        Some(FileKind::Parquet) => ("P", "Parquet"),
        Some(FileKind::Hdf5) => ("H", "HDF5"),
        Some(FileKind::Csv) => ("C", "CSV"),
        Some(FileKind::Other) => ("?", tr!("chrome-badge-other")),
        None => (tr!("chrome-badge-not-open"), tr!("chrome-badge-not-open")),
    }
}

/// The Carbon tag colour of a format's badge: each format its own. The names of
/// what scripts make are in some of these colours too, but these are badges with a letter on them.
pub fn badge_tag(t: &Tokens, kind: Option<FileKind>) -> Tag {
    match kind {
        Some(FileKind::Mdf) => t.tag_blue,
        Some(FileKind::Rpc3) => t.tag_purple,
        Some(FileKind::Parquet) => t.tag_magenta,
        Some(FileKind::Hdf5) => t.tag_green,
        Some(FileKind::Csv) => t.tag_cyan,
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
