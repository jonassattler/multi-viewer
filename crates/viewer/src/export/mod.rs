//! Plots as pictures: copied, saved, and exported with a look of their own.
//!
//! The button left of a plot's options copies it, saves it, or opens the Export window ([`ui`]);
//! the one over the map does that for the map, alone or with the plots below it, and the one over
//! the plots opens the window for all of them. A picture is laid out again at its size
//! ([`picture`]) as a [`sheet`] of shapes, which is what each kind of file is written from. The
//! copy and the file of the first two look as the plot does on the screen.
//!
//! None of it is done by the thread the window is drawn on: what there is to draw is taken as it
//! is at that time, a [`Subject`], and a job makes the picture of it and writes it.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use resvg::tiny_skia::Pixmap;
use serde::{Deserialize, Serialize};

use crate::analysis::layout::{is_here, is_table};
use crate::app::App;
use crate::files::{Jobs, Msg, SeriesKey};
use crate::geo::picture as geo;
use crate::layout::ItemId;
use crate::names::Name;
use crate::tab::Tab;
use crate::tr;

pub mod pdf;
pub mod picture;
pub mod sheet;
pub mod size;
pub mod ui;

pub use picture::{AxisNames, Corner, LineLook, Look, Plot, Row, Studio, Subject};
use sheet::Sheet;
pub use size::Size;

// --- kinds of files -----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    Png,
    Jpg,
    Svg,
    Pdf,
}

impl Format {
    pub const ALL: [Format; 4] = [Format::Png, Format::Jpg, Format::Svg, Format::Pdf];

    pub fn label(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpg => "JPG",
            Format::Svg => "SVG",
            Format::Pdf => "PDF",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Format::Png => tr!("export-png.hint"),
            Format::Jpg => tr!("export-jpg.hint"),
            Format::Svg => tr!("export-svg.hint"),
            Format::Pdf => tr!("export-pdf.hint"),
        }
    }

    /// The endings of its files, the one it is given first.
    fn endings(self) -> &'static [&'static str] {
        match self {
            Format::Png => &["png"],
            Format::Jpg => &["jpg", "jpeg"],
            Format::Svg => &["svg"],
            Format::Pdf => &["pdf"],
        }
    }

    /// The one a file is of by its name.
    fn of(path: &Path) -> Option<Format> {
        let ending = path.extension()?.to_str()?.to_lowercase();
        Format::ALL.into_iter().find(|f| f.endings().contains(&ending.as_str()))
    }

    /// Whether what is behind the plot can be left out.
    pub fn sees_through(self) -> bool {
        self != Format::Jpg
    }

    /// Whether the file has as many pixels as were asked for, not shapes.
    pub fn has_pixels(self) -> bool {
        matches!(self, Format::Png | Format::Jpg)
    }

    fn write(self, sheet: &Sheet) -> Result<Vec<u8>, String> {
        match self {
            Format::Png => sheet::png(&sheet.pixels()?, sheet.extent),
            Format::Jpg => sheet::jpeg(&sheet.pixels()?, sheet.extent),
            Format::Svg => Ok(sheet.svg().into_bytes()),
            Format::Pdf => Ok(pdf::write(sheet)),
        }
    }
}

// --- what is set --------------------------------------------------------------------------------

/// What the Export window sets, kept for the next time. Not the title, which is of one plot, and
/// not the watermark, which Options says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub size: Size,
    pub legend: bool,
    pub corner: Corner,
    /// The theme of the picture.
    pub dark: bool,
    pub transparent: bool,
    pub grid: bool,
    pub axes: bool,
    pub pins: bool,
    pub highlights: bool,
    /// As how many times as wide as on the screen the lines are.
    pub wider: f32,
    pub format: Format,
    /// Where the last picture was saved.
    pub folder: String,
    /// Of all plots: a file for each, and each with its name as its title.
    pub each: bool,
    pub titles: bool,
    /// What is in a picture of the map.
    pub map: geo::Choices,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices {
            size: Size::default(),
            legend: true,
            corner: Corner::Auto,
            dark: false,
            transparent: false,
            grid: true,
            axes: true,
            pins: true,
            highlights: true,
            wider: 1.0,
            format: Format::default(),
            folder: String::new(),
            each: false,
            titles: true,
            map: geo::Choices::default(),
        }
    }
}

/// The least and the most a line may be wider by.
pub const WIDER: std::ops::RangeInclusive<f32> = 0.25..=6.0;

impl Choices {
    /// As they may be, whatever was read.
    pub fn checked(mut self) -> Choices {
        self.size = self.size.checked();
        self.wider = if self.wider.is_finite() { self.wider } else { 1.0 };
        self.wider = self.wider.clamp(*WIDER.start(), *WIDER.end());
        self.map = self.map.checked();
        self
    }

    /// The folder the last picture was saved in, if it is still there.
    fn start(&self) -> Option<PathBuf> {
        let folder = PathBuf::from(&self.folder);
        (!self.folder.is_empty() && folder.is_dir()).then_some(folder)
    }
}

// --- pages --------------------------------------------------------------------------------------

/// One picture: which of a subject's plots or tables are in it, what of its map is over them if that is in it
/// too, how it looks, and what its file is called.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub plots: Range<usize>,
    pub map: Option<geo::Choices>,
    pub look: Look,
    pub name: String,
}

impl Page {
    /// Make it as large as its plots or tables need it to be, if it is not.
    fn grown(mut self, subject: &Subject) -> Page {
        let titled = !self.look.title.text().trim().is_empty();
        if !subject.tables.is_empty() {
            let tables = &subject.tables[self.plots.clone()];
            let [w, h] = self.look.pixels.map(|side| side as f32 / self.look.scale);
            let size = egui::vec2(w, h);
            let needs = picture::room_for(tables, subject.page.as_ref(), size, titled);
            let needs = [needs.x, needs.y].map(|side| (side * self.look.scale - 0.01).ceil());
            self.look.pixels[0] = self.look.pixels[0].max(needs[0] as u32);
            self.look.pixels[1] = self.look.pixels[1].max(needs[1] as u32);
            return self;
        }
        let map = self.map.map(|map| map.part());
        let (plots, page) = (&subject.plots[self.plots.clone()], subject.page.as_ref());
        let least = picture::least_height(plots, page, map, titled);
        let least = (least * self.look.scale).ceil() as u32;
        self.look.pixels[1] = self.look.pixels[1].max(least);
        self
    }

    fn draw(&self, studio: &mut Studio, subject: &Subject) -> Result<Sheet, String> {
        if !size::fits(self.look.pixels) {
            let [w, h] = self.look.pixels;
            return Err(tr!("export-too-many-pixels", w = w, h = h));
        }
        if !subject.tables.is_empty() {
            return studio.draw_tables(subject, &subject.tables[self.plots.clone()], &self.look);
        }
        studio.draw(subject, &subject.plots[self.plots.clone()], self.map, &self.look)
    }
}

/// How a picture that is copied or saved without the window looks: as on the screen, `size` large,
/// with `ppp` pixels a point.
fn as_shown(app: &App, size: egui::Vec2, ppp: f32) -> Look {
    let mark = &app.settings.watermark;
    Look {
        pixels: [size.x, size.y].map(|side| (side * ppp).round().max(1.0) as u32),
        scale: ppp,
        screen: ppp,
        extent: sheet::Extent::Pixels,
        dark: app.dark,
        title: Name::default(),
        legend: Some(Corner::Auto),
        called: app.settings.legend,
        names: HashMap::new(),
        transparent: false,
        grid: true,
        lines: app.settings.lines,
        wider: 1.0,
        axes: AxisNames::Units,
        pins: true,
        highlights: true,
        watermark: mark.enabled.then(|| mark.clone()),
    }
}

// --- names of files -----------------------------------------------------------------------------

/// `name` as a file can be called everywhere: without what some system has no names with.
fn file_name(name: &str) -> String {
    // Many systems take no more than 255 bytes, some of which are for a number and the ending.
    const MOST: usize = 80;
    const BYTES: usize = 200;
    let allowed = |c: char| match c {
        '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
        c if c.is_control() => '_',
        c => c,
    };
    let mut bytes = 0;
    let fits = |c: &char| {
        bytes += c.len_utf8();
        bytes <= BYTES
    };
    let name: String = name.chars().map(allowed).take(MOST).take_while(fits).collect();
    let name = name.trim().trim_end_matches(['.', ' ']).trim_start_matches('.');
    if name.is_empty() {
        return "plot".to_owned();
    }
    // Windows has devices by these names, whatever their ending is.
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.chars().count() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    if device {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

/// `name` with `ending` in `folder`, or with a number after it if there is a file called that.
fn free(folder: &Path, name: &str, ending: &str) -> PathBuf {
    let called = |n: u32| match n {
        1 => folder.join(format!("{name}.{ending}")),
        n => folder.join(format!("{name} ({n}).{ending}")),
    };
    (1..).map(called).find(|p| !p.exists()).unwrap_or_else(|| called(1))
}

/// Where a file is written that was asked to be at `path`, and as what: as its ending says, and
/// with the ending of `wanted` if it says nothing. The file dialog did not ask whether one of that
/// name may be replaced, so it is not.
fn written_to(path: &Path, wanted: Format) -> (PathBuf, Format) {
    if let Some(format) = Format::of(path) {
        return (path.to_owned(), format);
    }
    let name = path.file_name().map_or_else(|| "plot".into(), |n| n.to_string_lossy());
    let folder = path.parent().unwrap_or(Path::new(""));
    (free(folder, name.trim_end_matches('.'), wanted.endings()[0]), wanted)
}

// --- the clipboard ------------------------------------------------------------------------------

/// Where copies go.
pub enum Board {
    /// The system's clipboard, opened with the first copy. It is kept open: on some systems a copy
    /// is there only as long as who made it is.
    System(Option<arboard::Clipboard>),
    /// None of anyone's: the last copy, its size and its pixels, for the tests.
    Own(Option<([usize; 2], Vec<u8>)>),
}

impl Board {
    fn put(&mut self, map: &Pixmap) -> Result<(), String> {
        let size = [map.width() as usize, map.height() as usize];
        let bytes = sheet::rgba(map);
        match self {
            Board::Own(copy) => *copy = Some((size, bytes)),
            Board::System(open) => {
                let failed = |e: arboard::Error| tr!("export-no-clipboard", e = e.to_string());
                let board = match open {
                    Some(board) => board,
                    None => open.insert(arboard::Clipboard::new().map_err(failed)?),
                };
                let [width, height] = size;
                let image = arboard::ImageData { width, height, bytes: bytes.into() };
                board.set_image(image).map_err(failed)?;
            }
        }
        Ok(())
    }
}

// --- jobs ---------------------------------------------------------------------------------------

/// What a job did.
pub enum Done {
    /// The preview that was asked for with this number.
    Preview { stamp: u64, result: Result<egui::ColorImage, String> },
    /// A picture is on the clipboard: so many pixels of it.
    Copied(Result<[u32; 2], String>),
    /// These files were written; None if it was called off in the file dialog.
    Saved(Result<Option<Vec<PathBuf>>, String>),
}

/// What the application has for pictures.
pub struct Export {
    /// What draws them, one after the other.
    studio: Arc<Mutex<Studio>>,
    pub board: Arc<Mutex<Board>>,
    /// The Export window while it is open.
    pub window: Option<ui::Window>,
    /// What series are called in pictures, for those that were given another name.
    pub names: HashMap<SeriesKey, String>,
    /// What is being done besides previews, for the card that says so.
    pub doing: Option<String>,
    /// What that is a picture of: a plot, the map, a table, or a tab.
    noun: &'static str,
    /// What file dialogs are answered with instead of being shown, for the tests: a file or a
    /// folder, or None to call it off.
    pub answer: Option<Option<PathBuf>>,
}

/// What pictures are of, as the texts that say it tell it apart.
const PLOT: &str = "plot";
const MAP: &str = "map";
/// All plots of a page of the Analysis tab, or all tables of one of the KPIs tab.
const TAB: &str = "tab";
const TABLE: &str = "table";

impl Default for Export {
    fn default() -> Export {
        Export {
            studio: Arc::default(),
            board: Arc::new(Mutex::new(Board::System(None))),
            window: None,
            names: HashMap::new(),
            doing: None,
            noun: PLOT,
            answer: None,
        }
    }
}

/// A lock, also after a job that had it panicked: what is in it is made anew when it is not right.
fn hold<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What `work` makes; a panic is a bug, but must not leave the window waiting for ever.
fn surely<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(tr!("export-bug").to_owned()))
}

/// Pictures to make, and what with.
struct Order {
    studio: Arc<Mutex<Studio>>,
    subject: Arc<Subject>,
    pages: Vec<Page>,
    /// More are to come of these plots: what was made of them is kept.
    keep: bool,
}

impl Order {
    /// Let `work` draw, and then go of what is not needed any more.
    fn with<T>(&self, work: impl FnOnce(&mut Studio) -> Result<T, String>) -> Result<T, String> {
        let mut studio = hold(&self.studio);
        let result = surely(|| work(&mut studio));
        if !self.keep {
            studio.forget();
        }
        result
    }
}

/// Draws a PNG.
pub(crate) type Drawing = Box<dyn FnOnce() -> Result<Vec<u8>, String> + Send>;

fn copy_job(jobs: &Jobs, order: Order, board: Arc<Mutex<Board>>) {
    jobs.spawn(move |send| {
        let copied = order.with(|studio| {
            let page = order.pages.first().ok_or(tr!("export-nothing-to-copy"))?;
            let map = page.draw(studio, &order.subject)?.pixels()?;
            hold(&board).put(&map)?;
            Ok([map.width(), map.height()])
        });
        send(Msg::Export(Done::Copied(copied)));
    });
}

/// How a file dialog is asked, or what it says if it is not to be shown.
struct Ask {
    /// The folder to begin in.
    start: Option<PathBuf>,
    /// The name that is suggested, without its ending; None to ask for a folder.
    name: Option<String>,
    title: String,
    format: Format,
    /// Not for a picture, but for the values as text.
    csv: bool,
    answer: Option<Option<PathBuf>>,
}

impl Ask {
    fn ask(self) -> Option<PathBuf> {
        if let Some(answer) = self.answer {
            return answer;
        }
        let mut dialog = rfd::FileDialog::new();
        if let Some(start) = &self.start {
            dialog = dialog.set_directory(start);
        }
        let Some(name) = self.name else {
            return dialog.set_title(self.title).pick_folder();
        };
        if self.csv {
            let dialog = dialog.add_filter("CSV", &["csv"]).set_title(self.title);
            return dialog.set_file_name(format!("{name}.csv")).save_file();
        }
        // The kind that is wanted first: it is the one that is picked.
        let mut kinds = Format::ALL;
        kinds.sort_by_key(|k| *k != self.format);
        for kind in kinds {
            dialog = dialog.add_filter(kind.label(), kind.endings());
        }
        let name = format!("{name}.{}", self.format.endings()[0]);
        dialog.set_title(self.title).set_file_name(name).save_file()
    }
}

/// Write `text` as a CSV file.
fn save_text_job(jobs: &Jobs, text: String, ask: Ask) {
    let work = move |chosen: Option<PathBuf>| -> Result<Option<Vec<PathBuf>>, String> {
        let Some(mut path) = chosen else { return Ok(None) };
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
            let name = path.file_name().map_or_else(|| "table".into(), |n| n.to_string_lossy());
            path = free(path.parent().unwrap_or(Path::new("")), &name, "csv");
        }
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Some(vec![path]))
    };
    let done = |result| Msg::Export(Done::Saved(result));
    // macOS wants its dialogs on the main thread.
    if cfg!(target_os = "macos") {
        let chosen = ask.ask();
        jobs.spawn(move |send| send(done(work(chosen))));
    } else {
        jobs.spawn(move |send| send(done(work(ask.ask()))));
    }
}

fn save_job(jobs: &Jobs, order: Order, ask: Ask) {
    let (format, folder) = (ask.format, ask.name.is_none());
    let work = move |chosen: Option<PathBuf>| -> Result<Option<Vec<PathBuf>>, String> {
        let Some(chosen) = chosen else { return Ok(None) };
        order.with(|studio| {
            let mut written = Vec::with_capacity(order.pages.len());
            let digits = order.pages.len().to_string().len().max(2);
            for (n, page) in order.pages.iter().enumerate() {
                let (path, format) = if folder {
                    let name = format!("{:0digits$} {}", n + 1, file_name(&page.name));
                    (free(&chosen, &name, format.endings()[0]), format)
                } else {
                    written_to(&chosen, format)
                };
                let mut page = page.clone();
                page.look.transparent &= format.sees_through();
                let said = |why: String| match folder {
                    true => format!("{}: {why}", page.name),
                    false => why,
                };
                let sheet = page.draw(studio, &order.subject).map_err(said)?;
                let bytes = format.write(&sheet).map_err(said)?;
                std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                written.push(path);
            }
            Ok(Some(written))
        })
    };
    let done = |result| Msg::Export(Done::Saved(result));
    // macOS wants its dialogs on the main thread.
    if cfg!(target_os = "macos") {
        let chosen = ask.ask();
        jobs.spawn(move |send| send(done(work(chosen))));
    } else {
        jobs.spawn(move |send| send(done(work(ask.ask()))));
    }
}

/// Draw a page as `size` pixels, however many it has.
fn preview_job(jobs: &Jobs, order: Order, size: [u32; 2], stamp: u64) {
    jobs.spawn_quietly(move |send| {
        let drawn = order.with(|studio| {
            let page = order.pages.first().ok_or(tr!("export-nothing-to-show"))?;
            let map = page.draw(studio, &order.subject)?.pixels_at(size)?;
            let size = [map.width() as usize, map.height() as usize];
            Ok(egui::ColorImage::from_rgba_premultiplied(size, map.data()))
        });
        send(Msg::Export(Done::Preview { stamp, result: drawn }));
    });
}

// --- what is asked for --------------------------------------------------------------------------

impl App {
    /// A plot or a group as it is on the screen, with `ppp` pixels a point.
    fn shown_now(&self, item: ItemId, ppp: f32) -> (Arc<Subject>, Vec<Page>) {
        let subject = self.subject_of(&[item]);
        let look = as_shown(self, self.drawn_size(&subject), ppp);
        let plot = subject.plots.first().map(|p| p.name(look.called).to_string());
        let table = subject.tables.first().map(|table| table.name.to_string());
        self.one_page(subject, look, plot.or(table).unwrap_or_default())
    }

    /// All plots or tables of the tab of the Analysis or the KPIs that is open, the same way. None
    /// if there are none.
    fn page_now(&self, ppp: f32) -> Option<(Arc<Subject>, Vec<Page>)> {
        let subject = self.page_subject();
        let look = as_shown(self, self.drawn_size(&subject), ppp);
        let name = subject.page.as_ref().map(|page| page.name.clone()).unwrap_or_default();
        (!subject.is_empty()).then(|| self.one_page(subject, look, name))
    }

    fn one_page(&self, subject: Subject, look: Look, name: String) -> (Arc<Subject>, Vec<Page>) {
        let page = Page { plots: 0..subject.count(), map: None, look, name }.grown(&subject);
        (Arc::new(subject), vec![page])
    }

    /// What there is to draw of some items, which are on one tab: over time, or on a page.
    pub(crate) fn subject_of(&self, items: &[ItemId]) -> Subject {
        match items.first() {
            Some(&id) if is_here(id) => self.analysis.subject(self, items),
            Some(&id) if is_table(id) => self.kpi.subject(self, items),
            _ => self.pane.subject(self, items),
        }
    }

    /// All there is on the page of the Analysis or the KPIs tab that is open.
    pub(crate) fn page_subject(&self) -> Subject {
        let page = match self.on_kpis() {
            true => self.kpi.pages.active(),
            false => self.analysis.pages.active(),
        };
        let items: Vec<ItemId> = page.items().into_iter().map(|item| item.id).collect();
        match self.on_kpis() {
            true => self.kpi.subject(self, &items),
            false => self.analysis.subject(self, &items),
        }
    }

    /// How large what a subject is of is on the screen: a page, or one plot of it or over time.
    pub(crate) fn drawn_size(&self, subject: &Subject) -> egui::Vec2 {
        match &subject.tables[..] {
            [] => {}
            // Not cut off as it can be there.
            [one] => return one.as_shown() + egui::Vec2::splat(2.0 * picture::MARGIN),
            _ => return self.kpi.last.area.size(),
        }
        match (&subject.page, &subject.plots[..]) {
            (Some(_), all) => self.analysis.drawn_size(match all {
                [one] => Some(one.item),
                _ => None,
            }),
            (None, [one]) => self.pane.drawn_size(Some(one.item)),
            (None, _) => self.pane.drawn_size(None),
        }
    }

    /// The map as it is on the screen, and the plots below it if they are to be in its pictures.
    /// None if there is nothing on it.
    fn map_now(&self, ppp: f32) -> Option<(Arc<Subject>, Vec<Page>)> {
        let mut map = self.settings.export.map;
        map.all = false;
        let subject = self.map_subject();
        let chart = subject.map.as_ref()?;
        let (size, share) = self.map_size(chart.size(), map.plots && !subject.plots.is_empty());
        map.share = share;
        let legend = self.settings.export.legend.then_some(Corner::Auto);
        let look = Look { legend, ..as_shown(self, size, ppp) };
        let plots = if map.plots { 0..subject.plots.len() } else { 0..0 };
        let name = chart.name().to_string();
        let page = Page { plots, map: Some(map.checked()), look, name }.grown(&subject);
        Some((Arc::new(subject), vec![page]))
    }

    /// The map, and every plot below it but those that are minimised.
    pub(crate) fn map_subject(&self) -> Subject {
        let shown = self.pane.model.items.iter().filter(|i| !i.collapsed);
        let items: Vec<ItemId> = shown.map(|i| i.id).collect();
        let mut subject = self.pane.subject(self, &items);
        subject.map = self.map.chart(self);
        subject.loading |= self.geo.loading();
        subject
    }

    /// How large a picture of the map is for the map to be as large in it as it is on the screen,
    /// alone or with the plots below it; and how many percent of the height it has then.
    pub(crate) fn map_size(&self, map: egui::Vec2, plots: bool) -> (egui::Vec2, u8) {
        let alone = map + egui::Vec2::splat(2.0 * picture::MARGIN);
        if !plots {
            return (alone, geo::Choices::default().share);
        }
        let below = self.pane.drawn_size(None);
        let high = map.y + below.y;
        let size = egui::vec2(alone.x.max(below.x), alone.y + picture::UNDER_MAP + below.y);
        (size, (map.y / high * 100.0).round() as u8)
    }

    /// What is on the tab that is open, or one plot of it, as the AI is to see it: what draws a PNG
    /// of it on another thread. None while it is still being read.
    pub(crate) fn seen_by_ai(&self, item: Option<ItemId>) -> Result<Option<Drawing>, String> {
        /// So many pixels of the longer side a model looks at.
        const MOST: f32 = 1500.0;
        let now = |ppp: f32| match item {
            Some(item) => Some(self.shown_now(item, ppp)),
            None if self.tab == Tab::Geospatial => self.map_now(ppp),
            None if self.on_a_page() || self.on_kpis() => self.page_now(ppp),
            None => {
                let shown = self.pane.model.items.iter().filter(|i| !i.collapsed);
                let items: Vec<ItemId> = shown.map(|i| i.id).collect();
                let subject = self.subject_of(&items);
                let look = as_shown(self, self.drawn_size(&subject), ppp);
                (!items.is_empty()).then(|| self.one_page(subject, look, String::new()))
            }
        };
        let longest = |pages: &[Page]| pages.iter().flat_map(|p| p.look.pixels).max().unwrap_or(1);
        let none = || tr!("export-nothing-plotted").to_owned();
        let (subject, pages) = now(1.0).ok_or_else(none)?;
        if subject.loading {
            return Ok(None);
        }
        // It is laid out as on the screen, and has as many pixels as are of use.
        let ppp = (MOST / longest(&pages) as f32).min(1.5);
        let (subject, mut pages) = match (ppp - 1.0).abs() < 0.01 {
            true => (subject, pages),
            false => now(ppp).ok_or_else(none)?,
        };
        for page in &mut pages {
            page.look.watermark = None;
        }
        let order = self.order(subject, pages, false);
        Ok(Some(Box::new(move || {
            order.with(|studio| {
                let page = order.pages.first().ok_or(tr!("export-nothing-to-see"))?;
                Format::Png.write(&page.draw(studio, &order.subject)?)
            })
        })))
    }

    fn order(&self, subject: Arc<Subject>, pages: Vec<Page>, keep: bool) -> Order {
        Order { studio: self.export.studio.clone(), subject, pages, keep }
    }

    /// Put a picture of a plot as it is on the screen on the clipboard.
    pub(crate) fn copy_plot(&mut self, item: ItemId, ppp: f32) {
        if self.export.doing.is_some() {
            return;
        }
        let (subject, pages) = self.shown_now(item, ppp);
        self.copy(noun_of(item), self.order(subject, pages, false));
    }

    /// The same of the map, with the plots below it if its pictures have them.
    pub(crate) fn copy_map(&mut self, ppp: f32) {
        let Some((subject, pages)) = self.map_now(ppp).filter(|_| self.export.doing.is_none())
        else {
            return;
        };
        self.copy(MAP, self.order(subject, pages, false));
    }

    fn copy(&mut self, noun: &'static str, order: Order) {
        self.export.noun = noun;
        self.export.doing = Some(tr!("export-copying", noun = noun));
        copy_job(&self.jobs, order, self.export.board.clone());
    }

    fn save(&mut self, noun: &'static str, order: Order, name: Option<String>, format: Format) {
        self.export.noun = noun;
        self.export.doing = Some(tr!("export-saving", noun = noun));
        let title = match name {
            Some(_) => tr!("export-save-title", noun = noun),
            None => tr!("export-export-all-title", noun = noun),
        };
        let start = self.settings.export.start();
        let answer = self.export.answer.clone();
        let ask = Ask { start, name, title, format, csv: false, answer };
        save_job(&self.jobs, order, ask);
    }

    /// Ask for a file, and save a picture of a plot as it is on the screen there.
    pub(crate) fn save_plot(&mut self, item: ItemId, ppp: f32) {
        if self.export.doing.is_some() {
            return;
        }
        let (subject, pages) = self.shown_now(item, ppp);
        let name = pages.first().map(|p| file_name(&p.name));
        self.save(noun_of(item), self.order(subject, pages, false), name, Format::Png);
    }

    /// Ask for a file, and write the values of a table there as CSV.
    pub(crate) fn save_csv(&mut self, item: ItemId) {
        let subject = self.subject_of(&[item]);
        let Some(table) = subject.tables.first().filter(|_| self.export.doing.is_none()) else {
            return;
        };
        self.export.noun = TABLE;
        self.export.doing = Some(tr!("export-saving", noun = TABLE));
        let ask = Ask {
            start: self.settings.export.start(),
            name: Some(file_name(table.name.text())),
            title: tr!("kpi-as-csv").to_owned(),
            format: Format::default(),
            csv: true,
            answer: self.export.answer.clone(),
        };
        save_text_job(
            &self.jobs,
            crate::kpi::picture::csv(&table.table, self.settings.locale.sheet),
            ask,
        );
    }

    /// Put a picture of all plots of the tab that is open on the clipboard.
    pub(crate) fn copy_all(&mut self, ppp: f32) {
        let Some((subject, pages)) = self.page_now(ppp).filter(|_| self.export.doing.is_none())
        else {
            return;
        };
        self.copy(TAB, self.order(subject, pages, false));
    }

    /// Ask for a file, and save one there.
    pub(crate) fn save_all(&mut self, ppp: f32) {
        let Some((subject, pages)) = self.page_now(ppp).filter(|_| self.export.doing.is_none())
        else {
            return;
        };
        let name = pages.first().map(|p| file_name(&p.name));
        self.save(TAB, self.order(subject, pages, false), name, Format::Png);
    }

    /// The same of the map.
    pub(crate) fn save_map(&mut self, ppp: f32) {
        let Some((subject, pages)) = self.map_now(ppp).filter(|_| self.export.doing.is_none())
        else {
            return;
        };
        let name = pages.first().map(|p| file_name(&p.name));
        self.save(MAP, self.order(subject, pages, false), name, Format::Png);
    }

    /// Take what a job did.
    pub(crate) fn exported(&mut self, done: Done) {
        let window = self.export.window.as_mut();
        let noun = self.export.noun;
        let named = capital(noun);
        match done {
            Done::Preview { stamp, result } => {
                if let Some(window) = window {
                    window.seen(stamp, result);
                }
            }
            Done::Copied(result) => {
                self.export.doing = None;
                match (window, result) {
                    (Some(window), result) => window.copied(result),
                    (None, Ok([w, h])) => {
                        self.notify(tr!("export-copied-size", named = named, w = w, h = h), false);
                    }
                    (None, Err(e)) => {
                        self.notify(tr!("export-not-copied", noun = noun, e = e), true)
                    }
                }
            }
            Done::Saved(result) => {
                self.export.doing = None;
                match result {
                    Ok(None) => {}
                    Ok(Some(paths)) => {
                        let folder = paths.first().and_then(|p| p.parent());
                        if let Some(folder) = folder {
                            self.settings.export.folder = folder.display().to_string();
                        }
                        self.close_export();
                        self.notify(saved(&paths, noun), false);
                    }
                    Err(e) => match window {
                        Some(window) => window.failed(e),
                        None => self.notify(tr!("export-not-saved", noun = noun, e = e), true),
                    },
                }
            }
        }
    }
}

/// What pictures are of, as it begins what is said.
fn capital(noun: &str) -> &'static str {
    match noun {
        MAP => tr!("map-name"),
        TAB => tr!("export-tab"),
        TABLE => tr!("kpi-as-table"),
        _ => tr!("export-plot"),
    }
}

/// What a picture of an item is of.
fn noun_of(item: ItemId) -> &'static str {
    if is_table(item) {
        TABLE
    } else {
        PLOT
    }
}

/// What is said of files that were written.
fn saved(paths: &[PathBuf], noun: &str) -> String {
    match paths {
        [one] => tr!("export-saved-as", path = one.display()),
        _ => {
            let folder = paths.first().and_then(|p| p.parent()).unwrap_or(Path::new(""));
            tr!("export-saved-many", n = paths.len(), noun = noun, folder = folder.display())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_every_system_has_files_by() {
        for (name, file) in [
            ("speed [km/h]", "speed [km_h]"),
            ("a: b? \"c\" <d> | e*", "a_ b_ _c_ _d_ _ e_"),
            ("  trailing. . ", "trailing"),
            (".hidden", "hidden"),
            ("", "plot"),
            ("...", "plot"),
            ("con", "_con"),
            ("NUL.txt", "_NUL.txt"),
            ("com1", "_com1"),
            ("COMB", "COMB"),
            ("a\tb", "a_b"),
            ("Öldruck › Motor", "Öldruck › Motor"),
        ] {
            assert_eq!(file_name(name), file, "{name:?}");
        }
        assert_eq!(file_name(&"x".repeat(500)).len(), 80);
        assert_eq!(file_name(&"😀".repeat(500)).len(), 200);
    }

    #[test]
    fn a_file_is_what_its_ending_says_and_none_is_replaced_unasked() {
        let dir = std::env::temp_dir().join(format!("multi-viewer names {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let to = |name: &str, format| {
            let (path, format) = written_to(&dir.join(name), format);
            (path.file_name().unwrap().to_str().unwrap().to_owned(), format)
        };
        assert_eq!(to("a.SVG", Format::Png), ("a.SVG".to_owned(), Format::Svg));
        assert_eq!(to("a.jpeg", Format::Png), ("a.jpeg".to_owned(), Format::Jpg));
        assert_eq!(to("a", Format::Pdf), ("a.pdf".to_owned(), Format::Pdf));
        // What is after a dot is not always an ending.
        assert_eq!(to("run v1.2", Format::Png), ("run v1.2.png".to_owned(), Format::Png));
        for taken in ["a.png", "a (2).png"] {
            std::fs::write(dir.join(taken), "").unwrap();
        }
        assert_eq!(to("a", Format::Png).0, "a (3).png");
        // The dialog asked about this one.
        assert_eq!(to("a.png", Format::Png).0, "a.png");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn choices_fill_in_what_is_missing() {
        let some: Choices = ron::from_str("(dark: true, format: Svg)").unwrap();
        assert_eq!(some, Choices { dark: true, format: Format::Svg, ..Choices::default() });
        let text = ron::to_string(&some).unwrap();
        assert_eq!(ron::from_str::<Choices>(&text).unwrap(), some);
        let odd = Choices { wider: f32::INFINITY, ..Choices::default() };
        assert_eq!(odd.checked(), Choices::default());
    }
}
