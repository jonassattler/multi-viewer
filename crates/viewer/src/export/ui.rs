//! The Export window: how the picture of a plot, of all of them, or of the map is to look, beside
//! a preview of it that is drawn anew with every change.
//!
//! Nothing that is set here is kept until a picture is copied or saved: then it is there again
//! the next time, but for the title, which is of this picture.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{pos2, vec2, Color32, Context, Mesh, Rect, RichText, Sense, Ui, Vec2};

use super::size::{self, Ratio, Size, Unit};
use super::{file_name, noun_of, preview_job, MAP, PLOT, TAB, TABLE};
use super::{AxisNames, Choices, Corner, Format, Look, Page, Subject};
use crate::app::App;
use crate::carbon::{self, Button, Dropdown, Hint as _, Severity};
use crate::colourmap::Swatch;
use crate::files::SeriesKey;
use crate::geo::picture as geo;
use crate::layout::ItemId;
use crate::names::{FilePart, Legend, Name, Parts, SeriesPart};
use crate::settings::LineWidths;
use crate::text;
use crate::watermark::Watermark;

/// What a picture is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// A plot or a group.
    Plot(ItemId),
    /// All plots over time.
    All,
    /// All plots or tables of the tab of the Analysis or the KPIs that is open.
    Page,
    /// The map, alone or with the plots below it.
    Map,
}

/// The window while it is open.
pub struct Window {
    of: Of,
    subject: Arc<Subject>,
    pub choices: Choices,
    pub title: String,
    /// What the legend says of each series: at first, what Options says.
    pub called: Legend,
    pub names: HashMap<SeriesKey, String>,
    pub watermark: bool,
    /// The watermark there is.
    mark: Watermark,
    /// How wide the lines are on the screen.
    lines: LineWidths,
    /// How large it is on the screen, in pixels: of the map alone, and with the plots.
    screen: [[u32; 2]; 2],
    /// Of one file each, the one that is shown.
    shown: usize,
    preview: Preview,
    /// What came of copying or saving.
    said: Option<Result<String, String>>,
    /// What was answered: it is done a frame later, when a number that was still being written
    /// when the button was pressed has been taken.
    answered: Option<Answer>,
}

#[derive(Default)]
struct Preview {
    /// What was asked for last, and at what size; while it is drawn nothing else is asked for.
    asked: Option<(Page, [u32; 2])>,
    stamp: u64,
    drawing: bool,
    image: Option<egui::TextureHandle>,
    fresh: Option<egui::ColorImage>,
    failure: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Cancel,
    Copy,
    Save,
}

/// Where the window drew what is in it, for the self-test.
#[derive(Clone, Debug)]
pub struct Geom {
    pub rect: Rect,
    /// One picture, and one file each.
    pub each: [Rect; 2],
    /// Pixels and millimetres.
    pub units: [Rect; 2],
    pub preset: Rect,
    /// Width, height, and the ratio of the two.
    pub sides: [Rect; 3],
    pub title: Rect,
    pub legend: Rect,
    /// What the legend says of the file, and of the series.
    pub called: [Rect; 2],
    pub names: Vec<(SeriesKey, Rect)>,
    /// The light theme and the dark one.
    pub themes: [Rect; 2],
    pub watermark: Rect,
    pub format: Rect,
    pub more: Rect,
    /// The boxes under More Options: grid, axis names, pinned cursors, transparent.
    pub options: [Rect; 4],
    pub highlights: Rect,
    pub map: MapGeom,
    /// The entries of the list that is open.
    pub list: Vec<(String, Rect)>,
    pub preview: Rect,
    pub cancel: Rect,
    pub copy: Rect,
    pub save: Rect,
}

/// The same of what is there for a picture of the map.
#[derive(Clone, Copy, Debug)]
pub struct MapGeom {
    pub plots: Rect,
    /// The slider of its share of the height.
    pub share: Rect,
    pub tiles: Rect,
    pub scale: Rect,
    /// What of it is there: as in the window, and all of every path.
    pub part: [Rect; 2],
}

impl Default for MapGeom {
    fn default() -> MapGeom {
        let none = Rect::NOTHING;
        MapGeom { plots: none, share: none, tiles: none, scale: none, part: [none; 2] }
    }
}

impl Default for Geom {
    fn default() -> Geom {
        let none = Rect::NOTHING;
        Geom {
            rect: none,
            each: [none; 2],
            units: [none; 2],
            preset: none,
            sides: [none; 3],
            title: none,
            legend: none,
            called: [none; 2],
            names: Vec::new(),
            themes: [none; 2],
            watermark: none,
            format: none,
            more: none,
            options: [none; 4],
            highlights: none,
            map: MapGeom::default(),
            list: Vec::new(),
            preview: none,
            cancel: none,
            copy: none,
            save: none,
        }
    }
}

impl Window {
    /// Whether a file is written for each plot.
    fn each(&self) -> bool {
        let several = matches!(self.of, Of::All | Of::Page) && self.subject.count() > 1;
        several && self.choices.each
    }

    /// Whether it is of tables of KPIs.
    fn tables(&self) -> bool {
        !self.subject.tables.is_empty()
    }

    /// Whether some of them are bars or donuts.
    fn charts(&self) -> bool {
        self.subject.tables.iter().any(|table| table.is_chart())
    }

    /// Whether there are plots in it.
    fn plots(&self) -> bool {
        !self.subject.plots.is_empty() && (self.of != Of::Map || self.choices.map.plots)
    }

    fn count(&self) -> usize {
        if self.each() {
            self.subject.count()
        } else {
            1
        }
    }

    /// The `n`th picture.
    pub fn page(&self, n: usize) -> Page {
        let Choices { size, dark, transparent, grid, wider, pins, highlights, .. } = self.choices;
        let each = self.each();
        let plots = match (each, self.plots()) {
            (true, _) => n..n + 1,
            (false, true) => 0..self.subject.plots.len(),
            (false, false) if self.tables() => 0..self.subject.count(),
            (false, false) => 0..0,
        };
        let map = self.subject.map.as_ref().filter(|_| self.of == Of::Map);
        let there = if self.tables() { 0..0 } else { plots.clone() };
        let name = match (map, &self.subject.plots[there]) {
            (Some(map), _) => map.name(),
            (None, _) if self.of == Of::Page && !each => {
                let page = self.subject.page.as_ref();
                Name::plain(page.map_or("", |page| page.name.as_str()))
            }
            (None, _) if self.tables() => self.subject.tables[plots.start].name.clone(),
            (None, [one]) => one.name(self.called),
            (None, all) => Name::plain(format!("{} plots", all.len())),
        };
        let map = map.map(|_| self.choices.map);
        let title = match (each, self.choices.titles) {
            (false, _) => Name::plain(self.title.trim()),
            (true, true) => name.clone(),
            (true, false) => Name::default(),
        };
        let look = Look {
            pixels: size.in_pixels(),
            scale: size.scale(),
            screen: 1.0,
            extent: size.extent(),
            dark,
            title,
            legend: self.choices.legend.then_some(self.choices.corner),
            called: self.called,
            names: self.names.clone(),
            transparent: transparent && self.choices.format.sees_through(),
            grid,
            lines: self.lines.times(wider),
            wider,
            axes: if self.choices.axes { AxisNames::All } else { AxisNames::None },
            pins,
            highlights,
            watermark: self.watermark.then(|| self.mark.clone()),
        };
        // A file is called what its picture is, if that has a title.
        let titled = !each && !self.title.trim().is_empty();
        let name = if titled { self.title.trim().to_owned() } else { name.to_string() };
        Page { plots, map, look, name }.grown(&self.subject)
    }

    /// The preview that was asked for with `stamp` is there.
    pub(super) fn seen(&mut self, stamp: u64, result: Result<egui::ColorImage, String>) {
        if stamp != self.preview.stamp {
            return;
        }
        self.preview.drawing = false;
        match result {
            Ok(image) => (self.preview.fresh, self.preview.failure) = (Some(image), None),
            Err(why) => self.preview.failure = Some(why),
        }
    }

    pub(super) fn copied(&mut self, result: Result<[u32; 2], String>) {
        let said = |[w, h]: [u32; 2]| format!("Copied to the clipboard, {w} × {h} pixels");
        self.said =
            Some(result.map(said).map_err(|e| text::quoted(format!("It was not copied: {e}"))));
    }

    pub(super) fn failed(&mut self, why: String) {
        self.said = Some(Err(format!("It was not saved: {why}")));
    }

    /// What is shown, once it is there.
    pub fn previewed(&self) -> Option<Vec2> {
        let settled = !self.preview.drawing && self.preview.failure.is_none();
        self.preview.image.as_ref().filter(|_| settled).map(|i| i.size_vec2())
    }
}

impl App {
    /// Open the Export window for an item, for all of them, or for the map.
    pub(crate) fn open_export(&mut self, of: Of) {
        let subject = self.export_subject(of);
        if subject.is_empty() {
            return;
        }
        let drawn = match (of, &subject.map) {
            (Of::Map, Some(map)) => {
                let there = !subject.plots.is_empty();
                [false, true].map(|plots| self.map_size(map.size(), plots && there).0)
            }
            _ => [self.drawn_size(&subject); 2],
        };
        let pixels = |side: f32| (side * self.pixels_per_point).round().max(1.0) as u32;
        let screen = drawn.map(|size| [size.x, size.y].map(pixels));
        let mark = self.settings.watermark.clone();
        self.export.window = Some(Window {
            of,
            subject: Arc::new(subject),
            choices: self.settings.export.clone(),
            title: String::new(),
            called: self.settings.legend,
            names: self.export.names.clone(),
            watermark: mark.enabled,
            mark,
            lines: self.settings.lines,
            screen,
            shown: 0,
            preview: Preview::default(),
            said: None,
            answered: None,
        });
    }

    /// All there is to draw: over time of every plot, also those on other pages of the stack, but
    /// for those that are minimised.
    fn export_subject(&self, of: Of) -> Subject {
        let items: Vec<ItemId> = match of {
            Of::Map => return self.map_subject(),
            Of::Page => return self.page_subject(),
            Of::Plot(item) => vec![item],
            Of::All => {
                let all = self.pane.model.items.iter();
                all.filter(|i| !i.collapsed).map(|i| i.id).collect()
            }
        };
        self.subject_of(&items)
    }

    /// Close it, and let go of what was made for its pictures.
    pub(crate) fn close_export(&mut self) {
        self.export.window = None;
        let studio = self.export.studio.clone();
        // It can be in use, which is not waited for here.
        self.jobs.spawn_quietly(move |_| super::hold(&studio).forget());
    }
}

/// The window, if it is open, and what is answered in it.
pub fn dialog(ctx: &Context, app: &mut App) {
    app.chrome.export = None;
    let Some(mut window) = app.export.window.take() else { return };
    // What was still being read when it was opened.
    if window.subject.loading {
        let now = app.export_subject(window.of);
        let there = |s: &Subject| {
            let rows = s.plots.iter().flat_map(|p| &p.rows).filter(|r| !r.loading).count();
            rows + s.map.as_ref().map_or(0, geo::Chart::known)
        };
        if there(&now) != there(&window.subject) || !now.loading {
            window.subject = Arc::new(now);
            window.preview.asked = None;
        }
    }
    if window.subject.is_empty() {
        app.close_export();
        return;
    }
    let mut geom = Geom::default();
    let busy = app.export.doing.is_some();
    let answered = window.answered.take();
    let answer = show(ctx, &mut window, busy, &mut geom);
    app.chrome.export = Some(geom);
    if let Some(answer) = answer {
        window.answered = Some(answer);
        ctx.request_repaint();
    }
    match answered {
        Some(Answer::Cancel) => {
            app.close_export();
            return;
        }
        Some(doing) if !busy => {
            window.said = None;
            app.settings.export = window.choices.clone();
            app.export.names = window.names.clone();
            let pages: Vec<Page> = (0..window.count()).map(|n| window.page(n)).collect();
            let name = (!window.each()).then(|| file_name(&pages[0].name));
            let order = app.order(window.subject.clone(), pages, true);
            let noun = match window.of {
                Of::Map => MAP,
                Of::Page if !window.each() => TAB,
                Of::Plot(item) => noun_of(item),
                _ if window.tables() => TABLE,
                _ => PLOT,
            };
            match doing {
                Answer::Copy => app.copy(noun, order),
                _ => app.save(noun, order, name, window.choices.format),
            }
        }
        _ => {}
    }
    app.export.window = Some(window);
    app.want_preview(ctx);
}

impl App {
    /// Have the preview drawn, if it is not of what is set now, and nothing else is being drawn.
    fn want_preview(&mut self, ctx: &Context) {
        let Some(geom) = &self.chrome.export else { return };
        let room = geom.preview.size() * ctx.pixels_per_point();
        let Some(window) = &self.export.window else { return };
        let page = window.page(window.shown.min(window.count() - 1));
        if room.min_elem() < 1.0 || window.preview.drawing || !size::fits(page.look.pixels) {
            return;
        }
        let [w, h] = page.look.pixels.map(|side| side as f32);
        let share = (room.x / w).min(room.y / h).min(1.0);
        let size = [w, h].map(|side| (side * share).round().max(1.0) as u32);
        let asked = Some((page, size));
        if asked == window.preview.asked {
            return;
        }
        let pages = asked.iter().map(|(page, _)| page.clone()).collect();
        let order = self.order(window.subject.clone(), pages, true);
        let Some(window) = &mut self.export.window else { return };
        let preview = &mut window.preview;
        (preview.asked, preview.drawing) = (asked, true);
        preview.stamp += 1;
        preview_job(&self.jobs, order, size, preview.stamp);
    }
}

// --- the drawing --------------------------------------------------------------------------------

/// The column of what is set, and from there to the preview.
const COLUMN: f32 = 304.0;
const GAP: f32 = 24.0;
/// A field's height: Carbon's small.
const FIELD: f32 = 32.0;
/// What is in the window besides its two columns: the margins, the heading and the buttons.
const REST: f32 = 16.0 + 28.0 + 8.0 + 16.0 + 64.0;

fn show(ctx: &Context, window: &mut Window, busy: bool, geom: &mut Geom) -> Option<Answer> {
    let mut answer = None;
    let room = ctx.content_rect().size() - Vec2::splat(48.0);
    let width = room.x.clamp(640.0, 1120.0).floor();
    let height = (room.y - REST).clamp(200.0, 640.0).floor();
    let many = window.subject.count();
    let noun = if window.tables() { TABLE } else { PLOT };
    let heading = match window.of {
        Of::Plot(_) if window.tables() => "Export Table".to_owned(),
        Of::Plot(_) => "Export Plot".to_owned(),
        Of::Map => "Export Map".to_owned(),
        Of::Page if many == 1 => format!("Export Tab: 1 {noun}"),
        Of::Page => format!("Export Tab: {many} {noun}s"),
        Of::All if many == 1 => "Export All: 1 plot".to_owned(),
        Of::All => format!("Export All: {many} plots"),
    };
    let can = !busy && size::fits(window.page(0).look.pixels);
    let modal = carbon::modal(ctx, "export", width, |ui| {
        carbon::modal_close(ui);
        egui::Frame::new().inner_margin(16.0).show(ui, |ui| {
            carbon::modal_heading(ui, &heading);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                let down = egui::Layout::top_down(egui::Align::Min);
                ui.allocate_ui_with_layout(vec2(COLUMN, height), down, |ui| {
                    let scroll = egui::ScrollArea::vertical().id_salt("export settings");
                    scroll.auto_shrink(false).show(ui, |ui| {
                        // Beside the bar that is there when there is more.
                        ui.set_width(COLUMN - 12.0);
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        ui.add_enabled_ui(!busy, |ui| settings(ui, window, geom));
                    });
                });
                let beside = width - 2.0 * 16.0 - COLUMN - GAP;
                ui.allocate_ui_with_layout(vec2(beside, height), down, |ui| {
                    ui.set_width(beside);
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    picture(ui, window, geom, height);
                });
            });
        });
        let save = match (busy, window.each()) {
            (true, _) => "Working…",
            (false, true) => "Save All",
            (false, false) => "Save",
        };
        let one = !window.each();
        let buttons = [
            (Button::secondary("Cancel"), true),
            (Button::secondary("Copy to Clipboard"), can && one),
            (Button::primary(save), can),
        ];
        let [cancel, copy, save] = carbon::button_row(ui, width, buttons);
        (geom.cancel, geom.copy, geom.save) = (cancel.rect, copy.rect, save.rect);
        for (button, with) in
            [(&cancel, Answer::Cancel), (&copy, Answer::Copy), (&save, Answer::Save)]
        {
            if button.clicked() {
                answer = Some(with);
            }
        }
        if !one {
            copy.hint_disabled(format!("One picture can be copied, not a file for each {noun}"));
        }
    });
    if answer.is_none() && carbon::left(&modal) {
        answer = Some(Answer::Cancel);
    }
    geom.rect = modal.response.rect;
    answer
}

/// What is set, from the top down.
fn settings(ui: &mut Ui, window: &mut Window, geom: &mut Geom) {
    let width = ui.available_width();
    if window.of == Of::Map {
        map_of(ui, window, width, geom);
        ui.add_space(4.0);
    }
    let tables = window.tables();
    let noun = if tables { TABLE } else { PLOT };
    if matches!(window.of, Of::All | Of::Page) && window.subject.count() > 1 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let each = &mut window.choices.each;
            let one = carbon::radio_value(ui, each, false, "One picture");
            let all = carbon::radio_value(ui, each, true, "One file each");
            geom.each = [one.rect, all.rect];
            one.hint(match window.of {
                Of::Page => format!("All {noun}s where they are on the tab"),
                _ => "All plots below one another, on one time axis".to_owned(),
            });
            all.hint(format!(
                "A file for every {noun}, in a folder, numbered and with the {noun}'s name"
            ));
        });
        ui.add_space(4.0);
    }

    ui.label(carbon::key(ui, "File Type"));
    let format = &mut window.choices.format;
    let field = Dropdown::new("export format", format.label()).width(width).height(FIELD).pad(16.0);
    let field = field.show(ui, |ui| {
        for one in Format::ALL {
            let response = carbon::option(ui, format, one, one.label());
            geom.list.push((one.label().to_owned(), response.rect));
            response.hint(one.hint());
        }
    });
    geom.format = field.rect;
    ui.add_space(4.0);

    ui.label(carbon::key(ui, "Size"));
    let screen = window.screen[usize::from(window.plots())];
    size_of(ui, &mut window.choices.size, screen, geom);
    ui.add_space(4.0);

    if window.each() {
        let name = if tables { "Table Name as Title" } else { "Plot Name as Title" };
        let titles = carbon::checkbox(ui, &mut window.choices.titles, name);
        geom.title = titles.rect;
    } else {
        ui.label(carbon::key(ui, "Title"));
        let size = vec2(width, FIELD);
        geom.title = carbon::text_field(ui, &mut window.title, "export title", "None", size).rect;
    }
    ui.add_space(4.0);

    if window.charts() {
        geom.legend = carbon::checkbox(ui, &mut window.choices.legend, "Legend").rect;
        ui.add_space(4.0);
    }
    if !tables {
        legend_of(ui, window, width, geom);
    }

    let theme = match window.of {
        Of::Map => "Theme of the Map",
        _ if tables => "Theme of the Table",
        _ => "Theme of the Plot",
    };
    ui.label(carbon::key(ui, theme));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        geom.themes = [(false, "Light"), (true, "Dark")]
            .map(|(dark, name)| carbon::radio_value(ui, &mut window.choices.dark, dark, name).rect);
    });
    ui.add_space(4.0);

    let mark = carbon::checkbox(ui, &mut window.watermark, "Watermark");
    geom.watermark = mark.rect;
    mark.hint(
        "The one that is set in Options › Watermarking, whether it is switched on there or not",
    );
    ui.add_space(4.0);

    let (more, _) = carbon::accordion("More Options").show(ui, |ui| match tables {
        true => options_of_tables(ui, window, geom),
        false => options(ui, window, geom),
    });
    geom.more = more.rect;
}

/// What a legend is there for, and where it is.
fn legend_of(ui: &mut Ui, window: &mut Window, width: f32, geom: &mut Geom) {
    ui.horizontal(|ui| {
        ui.set_min_height(FIELD);
        let legend = carbon::checkbox(ui, &mut window.choices.legend, "Legend");
        geom.legend = legend.rect;
        // Beside it where it is, which is nowhere without it.
        let corner = &mut window.choices.corner;
        ui.add_enabled_ui(window.choices.legend, |ui| {
            let width = ui.available_width();
            let field = Dropdown::new("export corner", corner.label()).width(width).height(FIELD);
            field.pad(8.0).show(ui, |ui| {
                for one in Corner::ALL {
                    let response = carbon::option(ui, corner, one, one.label());
                    geom.list.push((one.label().to_owned(), response.rect));
                }
            });
        });
    });
    if window.choices.legend {
        let half = ((width - 8.0) / 2.0).floor();
        geom.called = legend_fields(ui, &mut window.called, half, false, &mut geom.list);
        names(ui, window, width, geom);
    }
    ui.add_space(4.0);
}

/// Whether what is behind it all is left out, where the file can have that.
fn transparent(ui: &mut Ui, choices: &mut Choices) -> egui::Response {
    let sees = choices.format.sees_through();
    let through = ui.add_enabled_ui(sees, |ui| {
        let mut none = false;
        let value = if sees { &mut choices.transparent } else { &mut none };
        carbon::checkbox(ui, value, "Transparent Background")
    });
    through.inner.hint_disabled("A JPG has no transparent parts")
}

/// What else there is to set for tables: bars have a grid behind them.
fn options_of_tables(ui: &mut Ui, window: &mut Window, geom: &mut Geom) {
    if window.charts() {
        geom.options[0] = carbon::checkbox(ui, &mut window.choices.grid, "Grid").rect;
    }
    geom.options[3] = transparent(ui, &mut window.choices).rect;
}

/// And for plots.
fn options(ui: &mut Ui, window: &mut Window, geom: &mut Geom) {
    let plots = window.plots();
    let Window { choices, subject, .. } = window;
    let pinned = subject.pinned() && plots;
    // A map of the Earth has neither.
    let has_axes = plots || subject.map.as_ref().is_some_and(|map| !map.is_earth());
    let boxes = ui.add_enabled_ui(has_axes, |ui| {
        let grid = carbon::checkbox(ui, &mut choices.grid, "Grid");
        (grid, carbon::checkbox(ui, &mut choices.axes, "Axis Names"))
    });
    let (grid, axes) = boxes.inner;
    let pins = ui.add_enabled_ui(pinned, |ui| {
        let mut none = false;
        let value = if pinned { &mut choices.pins } else { &mut none };
        carbon::checkbox(ui, value, "Pinned Cursors")
    });
    let marked = subject.highlighted();
    let marks = ui.add_enabled_ui(marked, |ui| {
        let mut none = false;
        let value = if marked { &mut choices.highlights } else { &mut none };
        carbon::checkbox(ui, value, "Highlights")
    });
    geom.highlights = marks.inner.rect;
    marks.inner.hint("What highlight scripts found").hint_disabled("Nothing is highlighted in it");
    let through = transparent(ui, choices);
    geom.options = [grid.rect, axes.rect, pins.inner.rect, through.rect];
    const NONE: &str = "A map of the Earth has no axes";
    grid.hint_disabled(NONE);
    axes.hint("The time, and the unit of the values").hint_disabled(NONE);
    pins.inner.hint_disabled(match plots {
        true => "None is pinned. A right click on a plot pins one",
        false => "There are no plots in it",
    });
    ui.horizontal(|ui| {
        let value = egui::DragValue::new(&mut choices.wider).range(super::WIDER).speed(0.02);
        let value = value.max_decimals(2).suffix(" ×").update_while_editing(false);
        number(ui, 80.0, value);
        ui.label("Line Width").hint("As many times as wide as on the screen");
    });
}

/// What there is to be in a picture of the map, and what of the map.
fn map_of(ui: &mut Ui, window: &mut Window, width: f32, geom: &mut Geom) {
    let plots = window.subject.plots.len();
    let Some(chart) = &window.subject.map else { return };
    let choices = &mut window.choices.map;
    ui.label(carbon::key(ui, "On the Picture"));
    let has = Has { plots: plots > 0, tiles: chart.has_tiles(), earth: chart.is_earth() };
    geom.map = boxes_of(ui, choices, has);
    ui.add_space(4.0);
    if choices.plots && plots > 0 {
        let (name, size) = ("Height of the Map", [width, FIELD]);
        let slider = carbon::percent(ui, name, &mut choices.share, geo::SHARES, size);
        geom.map.share = slider.rect;
        slider.hint("How much of the picture's height the map has, over the plots");
        ui.add_space(4.0);
    }
    ui.label(carbon::key(ui, "Part of the Map"));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let seen = carbon::radio_value(ui, &mut choices.all, false, "As in the window");
        let all = carbon::radio_value(ui, &mut choices.all, true, "All paths");
        geom.map.part = [seen.rect, all.rect];
        seen.hint("What the window shows of it now, and more to the sides if there is room");
        all.hint("All of every path, as large as it can be");
    });
}

/// What there is that can be in a picture of the map: plots, a map under the paths, and what a map
/// of the Earth alone has.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Has {
    pub plots: bool,
    pub tiles: bool,
    pub earth: bool,
}

/// The boxes of what is to be in it: in the window, and in the menu over the map.
pub(crate) fn boxes_of(ui: &mut Ui, choices: &mut geo::Choices, has: Has) -> MapGeom {
    let mut tick = |on: bool, value: &mut bool, name: &str, [says, why]: [&str; 2]| {
        let response = ui.add_enabled_ui(on, |ui| {
            let mut none = false;
            carbon::checkbox(ui, if on { value } else { &mut none }, name)
        });
        let rect = response.inner.rect;
        response.inner.hint(says).hint_disabled(why);
        rect
    };
    let says = ["Every plot that is not minimized, below the map", "Nothing is plotted"];
    let plots = tick(has.plots, &mut choices.plots, "Plots", says);
    let says = [
        "The map that is under the paths, with whom it is of",
        "There is no map under the paths. The list over the map picks one",
    ];
    let tiles = tick(has.tiles, &mut choices.tiles, "Background Map", says);
    let says = ["How long something on it is, and where north is", "Its axes say that"];
    let scale = tick(has.earth, &mut choices.scale, "Scale and Wind Rose", says);
    MapGeom { plots, tiles, scale, ..MapGeom::default() }
}

/// What a legend says of the file and of the series: a dropdown for each, `width` wide, one beside
/// the other; `in_menu`, where they are in one, which stays open. Where they are, and, in `seen`,
/// the entries of the list that is open.
pub(crate) fn legend_fields(
    ui: &mut Ui,
    legend: &mut Legend,
    width: f32,
    in_menu: bool,
    seen: &mut Vec<(String, Rect)>,
) -> [Rect; 2] {
    let field = |id: &str, now: &str| {
        let field = Dropdown::new(id, now).width(width).height(FIELD).pad(8.0);
        if in_menu {
            field.in_menu()
        } else {
            field
        }
    };
    let mut rects = [Rect::NOTHING; 2];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        ui.vertical(|ui| {
            ui.label(carbon::key(ui, "File in Legend"));
            let file = field("legend file", legend.file.label()).show(ui, |ui| {
                for one in FilePart::ALL {
                    let response = carbon::option(ui, &mut legend.file, one, one.label());
                    seen.push((one.label().to_owned(), response.rect));
                    response.hint(one.hint());
                }
            });
            rects[0] = file.rect;
        });
        ui.vertical(|ui| {
            ui.label(carbon::key(ui, "Series in Legend"));
            let series = field("legend series", legend.series.label()).show(ui, |ui| {
                for one in SeriesPart::ALL {
                    let response = carbon::option(ui, &mut legend.series, one, one.label());
                    seen.push((one.label().to_owned(), response.rect));
                    response.hint(one.hint());
                }
            });
            rects[1] = series.rect;
        });
    });
    rects
}

/// A number in a field of its own, `width` wide.
fn number(ui: &mut Ui, width: f32, value: egui::DragValue<'_>) -> egui::Response {
    carbon::number_field(ui, vec2(width, FIELD), value)
}

/// How large: in which unit, by name, as two sides and their ratio, and how large the texts are.
fn size_of(ui: &mut Ui, size: &mut Size, screen: [u32; 2], geom: &mut Geom) {
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let units = [(Unit::Pixels, "Pixels"), (Unit::Millimetres, "Millimeters")];
        geom.units =
            units.map(|(unit, name)| carbon::radio_value(ui, &mut size.unit, unit, name).rect);
    });
    let unit = size.unit;

    const SCREEN: &str = "As on the Screen";
    let on_screen = size.is(screen);
    let now = size.preset().unwrap_or(if on_screen { SCREEN } else { "Custom" });
    let mut picked = None;
    let preset = Dropdown::new("export preset", now).width(width).height(FIELD).pad(16.0);
    let preset = preset.show(ui, |ui| {
        let mut current = now;
        let mut entry = |ui: &mut Ui, name: &'static str, text: String, sides: [f64; 2]| {
            let response = carbon::option(ui, &mut current, name, text);
            geom.list.push((name.to_owned(), response.rect));
            if response.clicked() {
                picked = Some(sides);
            }
        };
        for (name, [w, h]) in unit.presets() {
            entry(ui, name, format!("{name}, {w} × {h}"), [*w, *h]);
        }
        if unit == Unit::Pixels {
            let [w, h] = screen;
            entry(ui, SCREEN, format!("{SCREEN}, {w} × {h}"), screen.map(f64::from));
        }
    });
    geom.preset = preset.rect;
    if let Some(sides) = picked {
        size.sides_mut().set_both(sides, unit);
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        const RATIO: f32 = 84.0;
        const TIMES: f32 = 8.0;
        let side = ((width - RATIO - TIMES - 3.0 * 6.0) / 2.0).floor();
        let suffix = match unit {
            Unit::Pixels => " px",
            Unit::Millimetres => " mm",
        };
        let decimals = usize::from(unit == Unit::Millimetres);
        let field = |ui: &mut Ui, value: &mut f64| {
            let value = egui::DragValue::new(value).range(unit.range()).speed(1.0).suffix(suffix);
            let value = value.max_decimals(decimals).update_while_editing(false);
            number(ui, side, value)
        };
        let sides = size.sides_mut();
        let mut wide = sides.width;
        let w = field(ui, &mut wide);
        if wide != sides.width {
            sides.set_width(wide, unit);
        }
        let (times, _) = ui.allocate_exact_size(vec2(TIMES, FIELD), Sense::hover());
        let ink = carbon::of(ui).text_secondary;
        let font = carbon::sans(carbon::BODY);
        ui.painter().text(times.center(), egui::Align2::CENTER_CENTER, "×", font, ink);
        let mut high = sides.height;
        let h = field(ui, &mut high);
        if high != sides.height {
            sides.set_height(high, unit);
        }
        let mut ratio = sides.ratio;
        let list = Dropdown::new("export ratio", ratio.label()).width(RATIO).height(FIELD);
        let list = list.show(ui, |ui| {
            for one in Ratio::ALL {
                let response = carbon::option(ui, &mut ratio, one, one.label());
                geom.list.push((one.label().to_owned(), response.rect));
            }
        });
        if ratio != sides.ratio {
            sides.set_ratio(ratio, unit);
        }
        geom.sides = [w.rect, h.rect, list.rect];
        list.hint("Width to height. Free, each is set on its own");
    });

    match unit {
        Unit::Pixels => {
            ui.add_space(4.0);
            carbon::percent(ui, "Text Size", &mut size.text, size::TEXT, [width, FIELD])
                .hint("Of the texts and the lines, which grow with the picture");
        }
        Unit::Millimetres => {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let half = ((width - 8.0) / 2.0).floor();
                ui.vertical(|ui| {
                    ui.label(carbon::key(ui, "Resolution"));
                    let value = egui::DragValue::new(&mut size.dpi).range(size::DPI);
                    number(ui, half, value.suffix(" DPI").update_while_editing(false));
                });
                ui.vertical(|ui| {
                    ui.label(carbon::key(ui, "Text Size"));
                    let value = egui::DragValue::new(&mut size.points).range(size::POINTS);
                    let value = value.speed(0.05).max_decimals(1).suffix(" pt");
                    number(ui, half, value.update_while_editing(false));
                });
            });
        }
    }
}

/// What the series of the picture are called in its legend, each in a field beside its colour.
fn names(ui: &mut Ui, window: &mut Window, width: f32, geom: &mut Geom) {
    let page = window.page(window.shown.min(window.count() - 1));
    let subject = window.subject.clone();
    let dark = window.choices.dark;
    // Those on the map first, which are there in their colors even if their plots are not.
    let mut all: Vec<(SeriesKey, Swatch, &Parts)> = Vec::new();
    let map = subject.map.iter().filter(|_| page.map.is_some()).flat_map(geo::Chart::series);
    all.extend(map.map(|(key, parts, scale)| (key, scale.swatch(), parts)));
    let rows = subject.plots[page.plots].iter().flat_map(|p| &p.rows);
    for (key, look) in rows.flat_map(super::Row::series) {
        if page.map.is_none() || all.iter().all(|(other, ..)| *other != key) {
            all.push((key, look.swatch(dark), &look.parts));
        }
    }
    /// With more of them they are in the way of what is below them.
    const FEW: usize = 6;
    let list = carbon::accordion("Names").default_open(all.len() <= FEW);
    list.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (key, swatch, parts) in all {
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(vec2(8.0, FIELD), Sense::hover());
                // As it is in the picture: on the ground of the picture's theme.
                let ground = carbon::tokens(dark).background;
                ui.painter().circle_filled(dot.center(), 5.5, ground);
                swatch.dot(ui.painter(), dot.center(), 4.5);
                let called = parts.said(window.called);
                let own = window.names.get(&key);
                let mut name = own.map_or(called.text(), String::as_str).to_owned();
                let size = vec2(width - 16.0, FIELD);
                let id = ("export name", key);
                let field = carbon::name_field(ui, &mut name, id, called.text(), size, |text| {
                    match text == called.text() {
                        true => called.clone(),
                        false => Name::plain(text),
                    }
                });
                if field.changed() {
                    if name == called.text() {
                        window.names.remove(&key);
                    } else {
                        window.names.insert(key, name);
                    }
                }
                geom.names.push((key, field.rect));
            });
        }
    });
}

/// The preview, and what there is to say of the picture under it.
fn picture(ui: &mut Ui, window: &mut Window, geom: &mut Geom, height: f32) {
    let t = carbon::of(ui);
    let width = ui.available_width();
    let count = window.count();
    window.shown = window.shown.min(count - 1);
    if window.each() {
        let called = |n: usize| {
            let Subject { plots, tables, .. } = &*window.subject;
            let table = tables.get(n).map(|table| table.name.clone());
            let name = table.unwrap_or_else(|| plots[n].name(window.called));
            let name = Name::plain(format!("{}. ", n + 1)).and(&name);
            name.job_on(&carbon::sans(carbon::BODY), Color32::PLACEHOLDER, t.layer_01)
        };
        let mut shown = window.shown;
        Dropdown::new("export shown", called(shown)).width(width).height(FIELD).pad(16.0).show(
            ui,
            |ui| {
                carbon::long_list(ui, count, |ui, n| {
                    carbon::option(ui, &mut shown, n, called(n));
                });
            },
        );
        window.shown = shown;
    }
    let page = window.page(window.shown);

    // From the bottom up: what is said takes its room first.
    let top = ui.cursor().top();
    let below = said_of(window, &page);
    let mut foot = 24.0;
    foot += below.len() as f32 * 44.0;
    let used = if window.each() { FIELD + 8.0 } else { 0.0 };
    let (area, _) =
        ui.allocate_exact_size(vec2(width, (height - used - foot).max(80.0)), Sense::hover());
    debug_assert!(area.top() >= top);
    geom.preview = area.shrink(8.0);
    let p = ui.painter();
    p.rect_filled(area, 0.0, t.layer_selected_01);
    if let Some(image) = window.preview.fresh.take() {
        let options = egui::TextureOptions::LINEAR;
        match &mut window.preview.image {
            Some(texture) => texture.set(image, options),
            None => {
                window.preview.image =
                    Some(ui.ctx().load_texture("export preview", image, options));
            }
        }
    }
    let [w, h] = page.look.pixels.map(|side| side as f32);
    let share = (geom.preview.width() / w).min(geom.preview.height() / h);
    let ppp = ui.ctx().pixels_per_point();
    let size = vec2(w, h) * share.min(1.0 / ppp);
    let corner = ((geom.preview.center() - size / 2.0) * ppp).round() / ppp;
    let rect = Rect::from_min_size(corner, size);
    match &window.preview.image {
        Some(image) if window.preview.failure.is_none() => {
            if page.look.transparent {
                chequered(p, rect);
            }
            // While another is drawn the last one is shown, in the shape that has.
            let was = image.size_vec2();
            let fits = (rect.width() / was.x).min(rect.height() / was.y);
            let at = Rect::from_center_size(rect.center(), was * fits);
            let at = if (at.size() - rect.size()).length() < 2.0 { rect } else { at };
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(image.id(), at, whole, Color32::WHITE);
        }
        _ if window.preview.drawing => {
            let at = Rect::from_center_size(area.center(), Vec2::splat(24.0));
            ui.put(at, carbon::spinner(ui, 24.0));
        }
        _ => {}
    }

    ui.label(
        RichText::new(described(&page, &window.choices))
            .size(carbon::LABEL)
            .color(t.text_secondary),
    );
    for (severity, text) in below {
        carbon::notification(ui, severity, |ui| {
            ui.add(egui::Label::new(&text).truncate()).hint(text);
        });
    }
}

/// What has to be said of a picture: that it cannot be made, how it differs from what was asked
/// for, and what came of it.
fn said_of(window: &Window, page: &Page) -> Vec<(Severity, String)> {
    let mut out = Vec::new();
    let asked = window.choices.size.in_pixels();
    let [w, h] = page.look.pixels;
    if !size::fits([w, h]) {
        out.push((Severity::Error, format!("{w} × {h} pixels are too many for a picture")));
    } else if let Some(why) = &window.preview.failure {
        out.push((Severity::Error, text::quoted(format!("It cannot be drawn: {why}"))));
    } else if window.tables() && (w > asked[0] || h > asked[1]) {
        let text = "Made larger than asked for, so that all of it is there";
        out.push((Severity::Info, text.to_owned()));
    } else if h > asked[1] {
        let text = match window.of {
            Of::Map => "Made higher than asked for, so that all of it can be read",
            _ => "Made higher than asked for, so that its plots can be read",
        };
        out.push((Severity::Info, text.to_owned()));
    }
    if window.subject.loading {
        out.push((Severity::Info, "Some samples are still being read".to_owned()));
    }
    match &window.said {
        Some(Ok(text)) => out.push((Severity::Success, text.clone())),
        Some(Err(text)) => out.push((Severity::Error, text.clone())),
        None => {}
    }
    out
}

/// How large a picture is, in a line.
fn described(page: &Page, choices: &Choices) -> String {
    let [w, h] = page.look.pixels;
    let pixels = format!("{w} × {h} pixels");
    let shapes = if choices.format.has_pixels() { "" } else { ", drawn as shapes" };
    match page.look.extent {
        super::sheet::Extent::Pixels => format!("{pixels}{shapes}"),
        super::sheet::Extent::Dpi(dpi) => {
            let [w, h] =
                size::on_paper([w, h], dpi).map(|mm| text::number((mm * 10.0).round() / 10.0));
            format!("{w} × {h} mm, {pixels}{shapes}")
        }
    }
}

/// The squares that stand for nothing being there.
fn chequered(p: &egui::Painter, rect: Rect) {
    const SIDE: f32 = 8.0;
    let mut mesh = Mesh::default();
    p.rect_filled(rect, 0.0, Color32::from_gray(0xff));
    let (across, down) =
        ((rect.width() / SIDE).ceil() as i32, (rect.height() / SIDE).ceil() as i32);
    for (x, y) in (0..down).flat_map(|y| (0..across).map(move |x| (x, y))) {
        if (x + y) % 2 == 1 {
            let at = rect.min + vec2(x as f32, y as f32) * SIDE;
            let square = Rect::from_min_size(at, Vec2::splat(SIDE)).intersect(rect);
            mesh.add_colored_rect(square, Color32::from_gray(0xe0));
        }
    }
    p.add(mesh);
}
