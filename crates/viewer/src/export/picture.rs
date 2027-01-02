//! A plot, a group or all of them as a picture: laid out from their samples at the size the
//! picture has, and not taken from the screen.
//!
//! The figures are made as the pane makes its own, and painted as it paints them, with a painter
//! of egui's that no window is behind; what it painted is what the [`Sheet`] is made of. So that a
//! picture can be as large as it may and take as long, all of this is done on another thread, from
//! a [`Subject`]: everything of the application there is to know for it, taken when it was asked
//! for.
//!
//! In a picture are the plots, and over them the map if it is one of that ([`geo`]), and nothing
//! around them: no names over them, which their legend has,
//! and no buttons. Several of them, the plots of a group drawn apart or all there are, are one
//! below the other on one time axis, which is numbered once, at the foot. Those of a page of the
//! Analysis tab are where they are on that, each on an x axis of its own, with what made it under
//! it.

use std::collections::HashMap;
use std::sync::Arc;

use egui::epaint::{PathShape, PathStroke};
use egui::{pos2, vec2, Align2, Color32, Context, FontId, Pos2, RawInput, Rect, Shape, Vec2};
use plotcore::{
    Axis, Figure, Scene, SceneRequest, TextRole, FORM_AREAS, FORM_BARS, FORM_IMAGE, FORM_RUNS,
};

use super::sheet::{bar, in_the_colours, Extent, Fonts, Sheet, What};
use crate::analysis::layout;
use crate::app::App;
use crate::carbon;
use crate::colourmap::{Scale, Swatch};
use crate::cursor::{self, Note};
use crate::figure::{self, Built, Dress, Named, OwnX, Paint, Pin, Recipe, RowId, Told};
use crate::files::SeriesKey;
use crate::geo::picture::{self as geo, Chart};
use crate::highlights::{self, Group};
use crate::i18n;
use crate::kpi::picture::{self as kpi, Drawn, With};
use crate::layout::ItemId;
use crate::names::{self, Name};
use crate::pane;
use crate::settings::{LineMode, LineWidths};
use crate::style::{self, LineStyle};
use crate::text;
use crate::tr;
use crate::watermark::{self, Watermark};

// --- what is drawn ------------------------------------------------------------------------------

/// What there is to draw, as it was shown when it was asked for.
pub struct Subject {
    pub plots: Vec<Plot>,
    /// The tables of the KPIs tab, where it is those a picture was asked of. There are no plots then.
    pub tables: Vec<Drawn>,
    /// The map over them, where it is that which a picture was asked of.
    pub map: Option<Chart>,
    /// The page of the Analysis or the KPIs tab they are on, by which each has its place.
    pub page: Option<layout::Page>,
    /// The time window the plots show, and all there is of time.
    pub x: Option<[f64; 2]>,
    pub whole: Option<[f64; 2]>,
    pub clock: bool,
    pub drawing: LineMode,
    /// Whether a cursor says the unit of a value.
    pub units: bool,
    pub pins: Vec<Pin>,
    /// Some samples are still being read.
    pub loading: bool,
}

/// A plot, or a group of them.
pub struct Plot {
    pub item: ItemId,
    pub rows: Vec<Row>,
    /// Its figures are side by side, and not one below the other.
    pub beside: bool,
}

impl Plot {
    /// What it is called: after its series, as their legend calls them.
    pub fn name(&self, called: names::Legend) -> Name {
        let looks = self.rows.iter().flat_map(|r| &r.looks);
        Name::list(&looks.map(|l| l.parts.said(called)).collect::<Vec<_>>(), 3)
    }
}

/// One figure.
pub struct Row {
    pub id: RowId,
    pub(crate) built: Built,
    pub(crate) recipe: Recipe,
    /// How each line of the recipe looks.
    pub looks: Vec<LineLook>,
    /// The y it shows; none, and it is fitted to what is in its time.
    pub y: Option<[f64; 2]>,
    /// The axes of their own that series have, where they are not fitted to them.
    pub own: HashMap<SeriesKey, [f64; 2]>,
    /// Its share of the height.
    pub weight: f32,
    /// The highlights on it.
    pub(crate) groups: Vec<Group>,
    /// Its own x axis, if it is not the time that all of them are over.
    pub(crate) across: Option<Across>,
    pub loading: bool,
}

/// The x axis of a figure of the Analysis tab: what it is, all there is of it, and what is seen.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Across {
    pub axes: Named,
    pub whole: Option<[f64; 2]>,
    pub shown: Option<[f64; 2]>,
}

pub struct LineLook {
    /// What its name is made of.
    pub parts: names::Parts,
    /// On a light ground, and on a dark one.
    pub colours: [Color32; 2],
    /// The colours of its values as they are drawn, if it is drawn in a colour map.
    pub scale: Option<Scale>,
    /// What the colours of a heat map say.
    pub map: Option<String>,
    pub style: LineStyle,
    /// Its samples are marked in the window.
    pub marked: bool,
}

impl LineLook {
    /// How a series is drawn, by the unit it is shown in, and whether its samples are marked now.
    pub fn of(app: &App, key: SeriesKey, unit: &str, marked: bool) -> LineLook {
        LineLook {
            parts: app.parts(key, unit),
            colours: [false, true].map(|dark| app.colour_in(key, dark)),
            scale: app.plot_scale(key),
            map: app.is_grid(key).then(|| app.value_axis(key).name()),
            style: app.style(key),
            marked,
        }
    }

    /// What stands for it beside its name, on a light ground or a dark one.
    pub fn swatch(&self, dark: bool) -> Swatch {
        let one = Swatch::One(self.colours[usize::from(dark)]);
        self.scale.as_ref().map_or(one, Scale::swatch)
    }

    /// The colour it has where it is at a value.
    fn colour_at(&self, y: f64, dark: bool) -> Color32 {
        self.scale.as_ref().map_or(self.colours[usize::from(dark)], |s| s.colour(y))
    }
}

impl Subject {
    /// How many plots or tables there are.
    pub fn count(&self) -> usize {
        self.plots.len().max(self.tables.len())
    }

    pub fn is_empty(&self) -> bool {
        self.count() == 0 && self.map.is_none()
    }

    /// Every series there is, with its name and colour, from top to bottom.
    pub fn series(&self) -> impl Iterator<Item = (SeriesKey, &LineLook)> {
        self.plots.iter().flat_map(|p| &p.rows).flat_map(Row::series)
    }

    /// Whether something is highlighted in what is drawn.
    pub fn highlighted(&self) -> bool {
        self.plots.iter().flat_map(|p| &p.rows).any(|row| !row.groups.is_empty())
            || self.map.as_ref().is_some_and(Chart::highlighted)
    }

    /// Whether a cursor is pinned in what is drawn.
    pub fn pinned(&self) -> bool {
        self.pins.iter().any(|p| p.everywhere || self.series().any(|(k, _)| k == p.key))
    }
}

// --- how it looks -------------------------------------------------------------------------------

/// Where the legend is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Corner {
    /// Where it hides the least of the lines, in each plot.
    #[default]
    Auto,
    TopRight,
    TopLeft,
    BottomRight,
    BottomLeft,
}

impl Corner {
    pub const ALL: [Corner; 5] =
        [Corner::Auto, Corner::TopRight, Corner::TopLeft, Corner::BottomRight, Corner::BottomLeft];

    pub fn label(self) -> &'static str {
        match self {
            Corner::Auto => tr!("export-corner-auto"),
            Corner::TopRight => tr!("export-corner-top-right"),
            Corner::TopLeft => tr!("export-corner-top-left"),
            Corner::BottomRight => tr!("export-corner-bottom-right"),
            Corner::BottomLeft => tr!("export-corner-bottom-left"),
        }
    }

    /// Where a legend of `size` is in `area`, `gap` from its edges.
    pub(crate) fn place(self, area: Rect, size: Vec2, gap: f32) -> Rect {
        let inside = area.shrink(gap);
        match self {
            Corner::Auto | Corner::TopRight => Align2::RIGHT_TOP,
            Corner::TopLeft => Align2::LEFT_TOP,
            Corner::BottomRight => Align2::RIGHT_BOTTOM,
            Corner::BottomLeft => Align2::LEFT_BOTTOM,
        }
        .align_size_within_rect(size, inside)
    }
}

/// How a picture is to look.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub pixels: [u32; 2],
    /// How many pixels are one of the units it is laid out in, a point of the window.
    pub scale: f32,
    /// As many as that on the screen it is to look as it does on: what is a pixel wide there is.
    pub screen: f32,
    pub extent: Extent,
    pub dark: bool,
    pub title: Name,
    pub legend: Option<Corner>,
    /// What the legend says of each series.
    pub called: names::Legend,
    /// What series are called in it, for those that are not called what they are.
    pub names: HashMap<SeriesKey, String>,
    pub transparent: bool,
    pub grid: bool,
    /// How wide the lines are, in units, and as how many times as wide as on the screen.
    pub lines: LineWidths,
    pub wider: f32,
    /// What the axes are named, if they are: the time as well as the unit of the values.
    pub axes: AxisNames,
    pub pins: bool,
    /// What highlight scripts found.
    pub highlights: bool,
    pub watermark: Option<Watermark>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AxisNames {
    None,
    /// The unit of the values alone, as in the window.
    #[default]
    Units,
    All,
}

/// The least a pane is high, in units, with some lines in it and with those of several series: a
/// picture too low for all of its plots is made higher.
const PANE_MIN: [f32; 2] = [84.0, 112.0];
/// Around the plots, between two of them, and between a map and the plots below it.
pub(super) const MARGIN: f32 = 8.0;
const GAP: f32 = 10.0;
pub(super) const UNDER_MAP: f32 = 16.0;
/// The title, and what is under it.
const TITLE: f32 = 16.0;
const TITLE_GAP: f32 = 8.0;
/// The numbers of an x axis, and its name.
const FOOT: f32 = 40.0;

/// How high a picture has to be at the least, in units, with some plots in it -- some of a page, if
/// they are on one -- and a map over them that has so much of the height.
pub fn least_height(
    plots: &[Plot],
    page: Option<&layout::Page>,
    map: Option<f32>,
    title: bool,
) -> f32 {
    let rows: Vec<&Row> = plots.iter().flat_map(|p| &p.rows).collect();
    let gaps = |n: usize| GAP * n.saturating_sub(1) as f32;
    let head = if title { TITLE + TITLE_GAP + 4.0 } else { 0.0 } + 2.0 * MARGIN;
    let plots = match page {
        None => rows.iter().map(|r| r.least()).sum::<f32>() + gaps(rows.len()) + FOOT,
        Some(page) => {
            // Large enough for every plot to have its share: how much of the height that is.
            const LARGE: f32 = 10_000.0;
            let room = Rect::from_min_size(Pos2::ZERO, Vec2::splat(LARGE));
            let needs = |(plot, cell): (&Plot, Rect)| {
                let own = plot.rows.iter().map(|r| r.least() + r.feet());
                let own = match plot.beside {
                    true => own.fold(0.0, f32::max),
                    false => own.sum::<f32>() + gaps(plot.rows.len()),
                };
                own * LARGE / cell.height()
            };
            cells(plots, page, room).into_iter().map(needs).fold(0.0, f32::max)
        }
    };
    head + match map {
        None => plots,
        Some(_) if rows.is_empty() => geo::LEAST,
        // Each has its share, and what it needs.
        Some(share) => (geo::LEAST / share).max(plots / (1.0 - share)) + UNDER_MAP,
    }
}

impl Row {
    pub fn series(&self) -> impl Iterator<Item = (SeriesKey, &LineLook)> {
        self.recipe.lines.iter().map(|l| l.key).zip(&self.looks)
    }

    fn least(&self) -> f32 {
        PANE_MIN[usize::from(self.recipe.shared.is_some())]
    }

    /// How high its x axes are, one below the other.
    fn feet(&self) -> f32 {
        FOOT * self.across.as_ref().map_or(1, |of| of.axes.own.len().max(1)) as f32
    }
}

/// Where the plots of a page are in `room`: as on the page, or in all of it if there is one alone.
fn cells<'a>(plots: &'a [Plot], page: &layout::Page, room: Rect) -> Vec<(&'a Plot, Rect)> {
    if let [one] = plots {
        return vec![(one, room)];
    }
    let (cells, _) = page.lay(room);
    let of = |plot: &'a Plot| {
        let (_, rect) = cells.iter().find(|(id, _)| *id == plot.item)?;
        Some((plot, *rect))
    };
    plots.iter().filter_map(of).collect()
}

// --- the drawing --------------------------------------------------------------------------------

/// A figure made for pictures, kept for the next one: making it again takes as long as its lines
/// are.
struct Kept {
    built: Built,
    figure: Figure,
    lines: Vec<(SeriesKey, i32)>,
}

/// What pictures are drawn with: a painter with no window, the fonts, the figures, and what the
/// map is drawn with.
pub struct Studio {
    ctx: Context,
    fonts: Fonts,
    figures: HashMap<RowId, Kept>,
    map: geo::Kit,
    /// What says where the axes of charts of KPIs are numbered.
    ruler: Option<Figure>,
    /// The room for the numbers under the plots.
    room: figure::Room,
}

/// The pixels a point has for the painter. It places letters on them, though there are none here:
/// the sheet has its own.
const FINE: f32 = 4.0;

fn input(size: Vec2) -> RawInput {
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        ..RawInput::default()
    };
    let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
    window.native_pixels_per_point = Some(FINE);
    input
}

impl Default for Studio {
    fn default() -> Studio {
        let ctx = Context::default();
        ctx.set_fonts(carbon::fonts());
        // Its fonts are there after its first frame.
        ctx.run_ui(input(vec2(100.0, 100.0)), |_| {}).drop_without_applying_deltas();
        let (fonts, map) = (Fonts::default(), geo::Kit::default());
        Studio {
            ctx,
            fonts,
            figures: HashMap::new(),
            map,
            ruler: None,
            room: figure::Room::default(),
        }
    }
}

/// Where a figure is on the picture, and what is in it.
struct Placed<'a> {
    row: &'a Row,
    rect: Rect,
    scene: Scene,
}

/// What is around the pane of a figure: left, right, above and below it.
#[derive(Clone, Copy, PartialEq)]
struct Gutters([f32; 4]);

impl Gutters {
    fn of(scene: &Scene) -> Gutters {
        let a = &scene.area;
        let right = scene.width - a.x - a.width;
        let below = scene.height - a.y - a.height;
        Gutters([a.x as f32, right as f32, a.y as f32, below as f32])
    }

    fn near(&self, other: &Gutters) -> bool {
        self.0.iter().zip(&other.0).all(|(a, b)| (a - b).abs() < 0.25)
    }
}

/// How large a picture has to be, in units, for all of some tables to be in it where it is to be
/// `size`.
pub(super) fn room_for(
    tables: &[Drawn],
    page: Option<&layout::Page>,
    size: Vec2,
    title: bool,
) -> Vec2 {
    let head = if title { TITLE + TITLE_GAP + 4.0 } else { 0.0 };
    let around = Vec2::splat(2.0 * MARGIN) + vec2(0.0, head);
    kpi::needs(tables, page, (size - around).max(Vec2::splat(1.0))) + around
}

/// An empty sheet that looks like that.
fn sheet_of(look: &Look) -> Sheet {
    let mut sheet = Sheet::new(look.pixels, look.scale, look.extent);
    sheet.title = look.title.text().trim().to_owned();
    sheet.ground = (!look.transparent).then_some(carbon::tokens(look.dark).background);
    sheet
}

impl Studio {
    /// Let go of the figures: they are as large as what is plotted; and of the map, whose file
    /// would stay open.
    pub fn forget(&mut self) {
        let map = std::mem::take(&mut self.map);
        crate::app::let_go((std::mem::take(&mut self.figures), map));
    }

    /// Draw `plots`, some of a subject's, one below the other; and with a `map` what that says of
    /// the subject's, over them.
    pub fn draw(
        &mut self,
        subject: &Subject,
        plots: &[Plot],
        map: Option<geo::Choices>,
        look: &Look,
    ) -> Result<Sheet, String> {
        let rows: Vec<&Row> = plots.iter().flat_map(|p| &p.rows).collect();
        let map = map.zip(subject.map.as_ref());
        if rows.iter().all(|r| r.recipe.lines.is_empty()) && map.is_none() {
            return Err(match subject.loading {
                true => tr!("export-still-reading").to_owned(),
                false => tr!("export-nothing-to-draw").to_owned(),
            });
        }
        // The watermark first: without it, there is to be no picture.
        let image = look.watermark.as_ref().map(watermark::image_of).transpose()?.flatten();
        let t = carbon::tokens(look.dark);
        let mut sheet = sheet_of(look);

        for (n, row) in rows.iter().enumerate() {
            self.dress(subject, row, look, n + 1 == rows.len());
        }
        let whole = sheet.rect().shrink(MARGIN);
        let title = self.title(look, whole.width());
        let head = title.as_ref().map_or(0.0, |g| g.size().y + TITLE_GAP);
        let mut room = whole.with_min_y(whole.top() + head);
        let map = map.map(|(choices, chart)| {
            let mut rect = room;
            if !rows.is_empty() {
                let high = (room.height() - UNDER_MAP) * choices.part();
                rect.max.y = room.top() + high.round();
                room.min.y = rect.bottom() + UNDER_MAP;
            }
            chart.lay(&mut self.map, &self.ctx, rect, look, choices)
        });
        let mut map = map.transpose()?;
        // Under everything else there is.
        if let Some((pane, image)) = map.as_mut().and_then(|m| Some((m.pane, m.ground.take()?))) {
            sheet.push(What::Image(pane, Arc::new(image), 1.0), None);
        }
        let placed = match &subject.page {
            Some(page) => self.place_on(page, plots, room, look)?,
            None => self.place(&rows, room, look)?,
        };

        let (figures, ctx, kit) = (&mut self.figures, &self.ctx, &mut self.map);
        let fonts: [FontId; TextRole::ALL.len()] = TextRole::ALL.map(figure::font_of);
        let mut once = true;
        let output = ctx.run_ui(input(sheet.rect().size()), |ui| {
            // egui may ask for a frame twice.
            if !std::mem::take(&mut once) {
                return;
            }
            let p = ui.painter().with_clip_rect(sheet.rect());
            if let Some(title) = title.clone() {
                // Over the panes, not over the numbers beside them.
                let first = placed.first().map_or(whole, Placed::pane);
                let pane = map.as_ref().map_or(first, |map| map.pane);
                let half = title.size().x / 2.0;
                let middle = pane.center().x.min(whole.right() - half).max(whole.left() + half);
                p.galley(pos2(middle, whole.top()), title, t.text_primary);
            }
            if let Some(map) = &map {
                map.paint(&p, kit);
            }
            for one in &placed {
                let Some(kept) = figures.get_mut(&one.row.id) else { continue };
                // The heat maps first: they are under every line, and hide the grid.
                let of_maps = one.scene.lines.iter().filter_map(|l| l.image.as_ref());
                let mut lines: Vec<Shape> =
                    of_maps.map(|image| sheet.image(image, one.rect.min)).collect();
                lines.extend(lines_of(&one.scene, one.rect.min));
                lines.extend(one.marks(kept, look));
                plotcore_egui::paint_frame(&p, one.rect.min.to_vec2(), &one.scene, &fonts, &lines);
                figure::say_why(&p, &one.scene, one.rect.min.to_vec2(), t.text_primary);
            }
            let mut boxes = paint_pins(&p, &placed, figures, subject, look);
            for (one, boxes) in placed.iter().zip(&mut boxes) {
                let from = one.rect.min.to_vec2();
                boxes.labels = highlights::labels(&one.scene).map(|r| r.translate(from)).collect();
            }
            for (one, boxes) in placed.iter().zip(&boxes) {
                if let Some(corner) = look.legend {
                    one.paint_legend(&p, look, corner, boxes);
                }
            }
        });
        sheet.take(output.shapes.clone(), &mut self.fonts);
        output.drop_without_applying_deltas();
        if let Some(mark) = &look.watermark {
            let fonts = &mut self.fonts;
            watermark::onto(&mut sheet, mark, image, look.dark, look.scale / look.screen, fonts);
        }
        Ok(sheet)
    }

    /// What is over a picture that has a title.
    fn title(&self, look: &Look, wide: f32) -> Option<Arc<egui::Galley>> {
        let there = !look.title.text().trim().is_empty();
        there.then(|| {
            let ink = carbon::tokens(look.dark).text_primary;
            let mut job = look.title.job(&carbon::semibold(TITLE), ink);
            job.wrap.max_width = wide;
            job.halign = egui::Align::Center;
            self.ctx.fonts_mut(|f| f.layout_job(job))
        })
    }

    /// Draw `tables`, some of a subject's: where they are on their page, or one that has all of it.
    pub fn draw_tables(
        &mut self,
        subject: &Subject,
        tables: &[Drawn],
        look: &Look,
    ) -> Result<Sheet, String> {
        let image = look.watermark.as_ref().map(watermark::image_of).transpose()?.flatten();
        let t = carbon::tokens(look.dark);
        let mut sheet = sheet_of(look);
        let whole = sheet.rect().shrink(MARGIN);
        let title = self.title(look, whole.width());
        let head = title.as_ref().map_or(0.0, |g| g.size().y + TITLE_GAP);
        let room = whole.with_min_y(whole.top() + head);
        let with = With { legend: look.legend.is_some(), grid: look.grid };
        let ruler = self.ruler.get_or_insert_with(figure::base_figure);
        figure::numbered(ruler, i18n::current().decimal);
        let mut once = true;
        let output = self.ctx.run_ui(input(sheet.rect().size()), |ui| {
            // egui may ask for a frame twice.
            if !std::mem::take(&mut once) {
                return;
            }
            let p = ui.painter().with_clip_rect(sheet.rect());
            if let Some(title) = title.clone() {
                p.galley(whole.center_top(), title, t.text_primary);
            }
            for (table, at) in kpi::cells(tables, subject.page.as_ref(), room) {
                table.paint(&p, t, ruler, at, with);
            }
        });
        sheet.take(output.shapes.clone(), &mut self.fonts);
        output.drop_without_applying_deltas();
        if let Some(mark) = &look.watermark {
            let fonts = &mut self.fonts;
            watermark::onto(&mut sheet, mark, image, look.dark, look.scale / look.screen, fonts);
        }
        Ok(sheet)
    }

    /// A row's figure as the picture is to have it, made if it is not there.
    fn dress(&mut self, subject: &Subject, row: &Row, look: &Look, last: bool) {
        if self.figures.get(&row.id).is_none_or(|k| k.built != row.built) {
            let mut figure = figure::base_figure();
            let lines = figure::make(&mut figure, &row.recipe);
            measure_with(&mut figure, &self.ctx);
            self.figures.insert(row.id, Kept { built: row.built.clone(), figure, lines });
        }
        let Some(Kept { figure: f, lines, .. }) = self.figures.get_mut(&row.id) else { return };
        let ground = carbon::tokens(look.dark).background;
        let Subject { drawing, mut clock, .. } = *subject;
        let (mut whole, mut shown, mut timed) = (subject.whole, subject.x, None);
        if let Some(of) = &row.across {
            (whole, shown, clock, timed) = (of.whole, of.shown, of.axes.clock, of.axes.timed());
        }
        Paint {
            dark: look.dark,
            drawing,
            clock,
            ground,
            pane: ground,
            crosshair: false,
            decimal: i18n::current().decimal,
        }
        .apply(f);
        let _ = f.set_text("grid", if look.grid { "loose" } else { "none" });
        let _ = f.set_style("lineWidth", f64::from(look.lines.one));
        // The names of the axes, each in its own way: see `make`.
        let units = look.axes != AxisNames::None;
        match &row.across {
            // Each has its own, called as on the page.
            Some(Across { axes, .. }) if units => axes.apply(f, lines),
            Some(Across { axes, .. }) => {
                let own = axes.own.iter().map(|x| OwnX { x: String::new(), ..x.clone() }).collect();
                Named { x: String::new(), own, ..axes.clone() }.apply(f, lines);
            }
            None => {
                let name = if look.axes == AxisNames::All { tr!("info-time") } else { "" };
                let _ = f.set_text("xLabel", name);
            }
        }
        // The time is numbered once, under the last of them.
        let _ = f.set_bool("xAxis", last || row.across.is_some());
        for ((_, line), of) in lines.iter().zip(&row.looks) {
            let colour = figure::rgba(of.colours[usize::from(look.dark)], 1.0);
            let scale = of.scale.clone();
            let width = look.lines.of(scale.is_some());
            let map = of.map.as_ref().map(|name| if units { name.clone() } else { String::new() });
            let dress =
                Dress { colour: Some(colour), scale, width, dark: look.dark, map, lit: false };
            dress.put_on(f, *line);
        }
        let common = row.recipe.common_name().filter(|_| units).unwrap_or_default();
        let _ = f.set_text("yLabel", common);
        for ((_, line), of) in lines.iter().zip(&row.recipe.lines) {
            if row.recipe.shared.is_some() {
                let _ = f.set_line_text(*line, "axisLabel", if units { &of.axis } else { "" });
            }
        }
        // The view last: what it is fitted to is there now.
        let [lo, hi] = whole.unwrap_or([f64::NAN, f64::NAN]);
        let _ = f.set_number("fitXLow", lo);
        let _ = f.set_number("fitXHigh", hi);
        for (_, line) in lines.iter() {
            let _ = f.set_line_number(*line, "scale", 1.0);
            let _ = f.set_line_number(*line, "shift", 0.0);
        }
        let _ = f.reset_view();
        if let Some([a, b]) = shown {
            let _ = f.set_x_view(a, b);
            if let Some([lo, hi]) = row.y {
                let _ = f.set_view(a, b, lo, hi);
            }
        }
        figure::own_axes(f, lines, &row.own);
        let (feet, log) = match &row.across {
            Some(across) => (figure::feet_of(f, lines, &across.axes), across.axes.log[0]),
            None => {
                let v = f.view();
                (vec![([v[0], v[1]], clock)], false)
            }
        };
        self.room.make(&self.ctx, f, &feet, log);
        let groups: &[_] = if look.highlights { &row.groups } else { &[] };
        highlights::put_on(f, lines, groups, timed, look.dark);
    }

    /// Lay the figures out in `room`, one below the other, their panes as wide as one another and
    /// as high as their shares.
    fn place<'a>(
        &mut self,
        rows: &[&'a Row],
        room: Rect,
        look: &Look,
    ) -> Result<Vec<Placed<'a>>, String> {
        let rects = |gutters: &[Gutters]| -> Vec<Rect> {
            let side = |n: usize| gutters.iter().map(|g| g.0[n]).fold(0.0, f32::max);
            let (left, right) = (room.left() + side(0), room.right() - side(1));
            let right = right.max(left + 1.0);
            let gaps = GAP * rows.len().saturating_sub(1) as f32;
            let around: f32 = gutters.iter().map(|g| g.0[2] + g.0[3]).sum();
            let shares: Vec<(f32, f32)> = rows.iter().map(|r| (r.least(), r.weight)).collect();
            let panes = pane::distribute((room.height() - gaps - around).max(1.0), &shares);
            let mut y = room.top();
            let place = |(height, Gutters([l, r, above, below])): (f32, &Gutters)| {
                let rect = Rect::from_min_max(
                    pos2(left - l, y),
                    pos2(right + r, y + above + height + below),
                );
                y = rect.bottom() + GAP;
                rect
            };
            panes.into_iter().zip(gutters).map(place).collect()
        };
        self.settle(rows, look, rects)
    }

    /// Lay the figures out where they are on their page, those one below the other with their panes
    /// in line.
    fn place_on<'a>(
        &mut self,
        page: &layout::Page,
        plots: &'a [Plot],
        room: Rect,
        look: &Look,
    ) -> Result<Vec<Placed<'a>>, String> {
        let (mut rows, mut columns, mut beside) = (Vec::new(), Vec::new(), Vec::new());
        for (plot, cell) in cells(plots, page, room) {
            let first = rows.len();
            rows.extend(&plot.rows);
            columns.extend(pane::shares(cell, plot.rows.len(), GAP, plot.beside));
            if plot.beside {
                beside.push(first..rows.len());
            }
        }
        let rects = |gutters: &[Gutters]| {
            let mut rects = pane::in_line(&columns, |i| {
                let [left, right, ..] = gutters[i].0;
                [left, right]
            });
            for some in &beside {
                let feet = |i: usize| {
                    let [.., above, below] = gutters[some.start + i].0;
                    [above, below]
                };
                let level = pane::at_one_height(&rects[some.clone()], feet);
                rects.splice(some.clone(), level);
            }
            rects
        };
        self.settle(&rows, look, rects)
    }

    /// The figures where `rects` has them by what is around their panes. That goes by their
    /// numbers, and they by how large it is: some turns, and it holds still.
    fn settle<'a>(
        &mut self,
        rows: &[&'a Row],
        look: &Look,
        rects: impl Fn(&[Gutters]) -> Vec<Rect>,
    ) -> Result<Vec<Placed<'a>>, String> {
        let [left, right] = figure::GUTTERS;
        let mut gutters = vec![Gutters([left, right, 8.0, 8.0]); rows.len()];
        for _ in 0..4 {
            let placed = rects(&gutters);
            let mut now = Vec::with_capacity(rows.len());
            for (row, rect) in rows.iter().zip(&placed) {
                now.push(Gutters::of(&self.scene(row, rect.size(), look.scale, 0)?));
            }
            let still = now.iter().zip(&gutters).all(|(a, b)| a.near(b));
            gutters = now;
            if still {
                break;
            }
        }
        let mut out = Vec::with_capacity(rows.len());
        for (row, rect) in rows.iter().zip(rects(&gutters)) {
            let scene = self.scene(row, rect.size(), look.scale, FORMS)?;
            out.push(Placed { row, rect, scene });
        }
        Ok(out)
    }

    /// A row's figure at a size, with these forms of its lines.
    fn scene(&mut self, row: &Row, size: Vec2, scale: f32, forms: i32) -> Result<Scene, String> {
        let f = &mut self.figures.get_mut(&row.id).ok_or(tr!("export-no-figure"))?.figure;
        let [w, h] = [size.x, size.y].map(|side| f64::from(side.max(1.0)));
        f.set_size(w, h, f64::from(scale)).map_err(|e| e.to_string())?;
        // The ground is the sheet's: one for all of them.
        let request = SceneRequest { forms, transparent: true, ..SceneRequest::default() };
        f.scene_for(&request).map_err(|e| e.to_string())
    }
}

/// What a picture is made of: the lines as they are, and what is filled and coloured in.
const FORMS: i32 = FORM_RUNS | FORM_BARS | FORM_AREAS | FORM_IMAGE;

/// Tell a figure how large a text is: as the painter sets it.
pub(crate) fn measure_with(figure: &mut Figure, ctx: &Context) {
    let [wide, tall, high] = [(); 3].map(|()| ctx.clone());
    let width = move |text: &str, role: TextRole| {
        let galley = wide.fonts_mut(|f| {
            f.layout_no_wrap(text.to_owned(), figure::font_of(role), Color32::WHITE)
        });
        f64::from(galley.size().x)
    };
    let height =
        move |role: TextRole| f64::from(tall.fonts_mut(|f| f.row_height(&figure::font_of(role))));
    let digits = move |role: TextRole| plotcore_egui::digit_height(&high, &figure::font_of(role));
    let _ = figure.set_text_measure_digits(Box::new(width), Box::new(height), Box::new(digits));
}

pub(crate) fn area_of(scene: &Scene) -> Rect {
    let a = &scene.area;
    let [x, y, w, h] = [a.x, a.y, a.width, a.height].map(|v| v as f32);
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// How much of the lines of a scene is under `rect`: how long they are in it.
fn hidden(scene: &Scene, rect: Rect) -> f32 {
    let at = |p: &[f64; 2]| pos2(p[0] as f32, p[1] as f32);
    let mut sum = 0.0;
    for line in scene.lines.iter().filter(|l| !l.casing) {
        for pair in line.runs.iter().flat_map(|run| run.windows(2)) {
            sum += within(rect, at(&pair[0]), at(&pair[1]));
        }
        for corners in line.bars.chunks_exact(2) {
            let bar = Rect::from_two_pos(at(&corners[0]), at(&corners[1])).intersect(rect);
            if bar.is_positive() {
                sum += bar.height();
            }
        }
    }
    sum
}

/// How long the part of `a`..`b` is that is in `rect`.
pub(crate) fn within(rect: Rect, a: Pos2, b: Pos2) -> f32 {
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for (a, d, range) in [(a.x, b.x - a.x, rect.x_range()), (a.y, b.y - a.y, rect.y_range())] {
        if d == 0.0 {
            if !range.contains(a) {
                return 0.0;
            }
            continue;
        }
        let (enters, leaves) = ((range.min - a) / d, (range.max - a) / d);
        from = from.max(enters.min(leaves));
        to = to.min(enters.max(leaves));
    }
    (to - from).max(0.0) * (b - a).length()
}

/// The lines of a scene that begins at `min`, as shapes: those of a dense one, its bars, as they
/// are, and not on whole pixels.
pub(crate) fn lines_of(scene: &Scene, min: Pos2) -> Vec<Shape> {
    let at = |p: &[f64; 2]| min + vec2(p[0] as f32, p[1] as f32);
    let mut out = Vec::new();
    // What is filled is under every line.
    for line in scene.lines.iter().filter(|line| line.fill.alpha > 0.0) {
        let fill = plotcore_egui::colour(line.fill);
        for ring in &line.rings {
            let points = ring.iter().map(at).collect();
            out.push(Shape::Path(PathShape {
                points,
                closed: true,
                fill,
                stroke: PathStroke::NONE,
            }));
        }
    }
    for line in &scene.lines {
        let ink = plotcore_egui::colour(line.colour);
        let stroke = plotcore_egui::stroke_of(line, min.to_vec2());
        if !line.bars.is_empty() {
            let bars = line.bars.chunks_exact(2);
            let bars = bars.map(|c| bar(Rect::from_two_pos(at(&c[0]), at(&c[1])), ink));
            let colours = (!line.shades.is_empty()).then(|| in_the_colours(stroke.clone()));
            out.push(Shape::Vec(bars.chain(colours).collect()));
        }
        for run in &line.runs {
            out.push(Shape::line(run.iter().map(at).collect(), stroke.clone()));
        }
        // Those of a scatter; one that is dense is a picture instead.
        for point in &line.markers {
            out.push(Shape::circle_filled(at(point), line.marker_radius as f32, ink));
        }
    }
    out
}

impl Placed<'_> {
    fn pane(&self) -> Rect {
        area_of(&self.scene).translate(self.rect.min.to_vec2())
    }

    /// The marks on the samples, as the window has them.
    fn marks(&self, kept: &mut Kept, look: &Look) -> Vec<Shape> {
        let Kept { figure, lines, .. } = kept;
        let width = self.scene.area.width as f32;
        let mut out = Vec::new();
        for ((of, recipe), (_, line)) in
            self.row.looks.iter().zip(&self.row.recipe.lines).zip(lines)
        {
            let LineLook { style, colours, marked, .. } = of;
            if figure::is_scatter(recipe.over.as_ref().map(|over| &*over.analysis)) {
                continue;
            }
            let Some(samples) = recipe.samples() else { continue };
            let at = figure::marked(figure, *line, samples, style.marks, width, *marked);
            let ink = colours[usize::from(look.dark)];
            let drawn = figure::line_in(&self.scene, *line).filter(|l| !l.shades.is_empty());
            let radius = style::mark_radius(look.lines.of(drawn.is_some()));
            for v in at.into_iter().flatten() {
                let ink = drawn.map_or(ink, |l| figure::colour_on(l, v));
                out.extend(style::mark(self.rect.min + v, style.shape, radius, ink));
            }
        }
        out
    }

    /// Paint its legend into a corner of its pane, off the `boxes` in it if it can choose.
    fn paint_legend(&self, p: &egui::Painter, look: &Look, corner: Corner, boxes: &Boxes) {
        let pane = self.pane();
        let Some(Legend { size, entries }) = Legend::of(p, self.row, look, pane.size()) else {
            return;
        };
        let hides = |corner: Corner| {
            let rect = corner.place(pane, size, LEGEND_GAP);
            let boxes = boxes.values.iter().chain(&boxes.times).chain(&boxes.labels);
            let boxes = boxes.map(|b| b.intersect(rect)).filter(|b| b.is_positive());
            let lines = hidden(&self.scene, rect.translate(-self.rect.min.to_vec2()));
            lines + boxes.map(|b| b.area()).sum::<f32>()
        };
        let corner = match corner {
            Corner::Auto => {
                let corners = Corner::ALL.into_iter().filter(|c| *c != Corner::Auto);
                let judged = corners.map(|c| (c, hides(c)));
                let best = judged.reduce(|a, b| if b.1 < a.1 { b } else { a });
                best.map_or(Corner::TopRight, |(c, _)| c)
            }
            corner => corner,
        };
        let t = carbon::tokens(look.dark);
        let rect = corner.place(pane, size, LEGEND_GAP);
        let edge = egui::Stroke::new(1.0, t.border_subtle_01);
        let ground = t.background.gamma_multiply(0.9);
        p.rect(rect, 0.0, ground, edge, egui::StrokeKind::Inside);
        for Entry { at, of, name } in entries {
            let at = rect.min + at;
            let middle = at.y + LEGEND_ROW / 2.0;
            if let Some(of) = of {
                // Wide enough for its colours to be told from the others'.
                let ink = match of.swatch(look.dark) {
                    Swatch::One(ink) => {
                        let wide = look.lines.one.max(2.0);
                        let stroke = egui::Stroke::new(wide, ink);
                        p.hline(at.x..=at.x + LEGEND_SWATCH, middle, stroke);
                        ink
                    }
                    // A piece of each of its colours, from the first to the last.
                    all => {
                        let colours = all.colours();
                        let wide = look.lines.mapped.max(3.0);
                        let one = vec2(LEGEND_SWATCH / colours.len() as f32, wide);
                        for (i, &c) in colours.iter().enumerate() {
                            let corner = pos2(at.x + one.x * i as f32, middle - wide / 2.0);
                            p.rect_filled(Rect::from_min_size(corner, one), 0.0, c);
                        }
                        colours[colours.len() / 2]
                    }
                };
                if of.marked {
                    let centre = pos2(at.x + LEGEND_SWATCH / 2.0, middle);
                    let mapped = matches!(of.swatch(look.dark), Swatch::Many(_));
                    let radius = style::mark_radius(look.lines.of(mapped));
                    p.extend(style::mark(centre, of.style.shape, radius, ink));
                }
            }
            let x = at.x + LEGEND_SWATCH + LEGEND_PAD;
            carbon::paint_centred(p, x, middle, name, 0.0, t.text_primary);
        }
    }
}

// --- the legend ---------------------------------------------------------------------------------

/// From a legend to the edges of the pane, around what is in it, and how high a name is.
const LEGEND_GAP: f32 = 8.0;
const LEGEND_PAD: f32 = 8.0;
const LEGEND_ROW: f32 = 18.0;
/// The piece of its line beside each name.
const LEGEND_SWATCH: f32 = 16.0;

/// The names of the lines in a plot: in columns, if it is too low to have them in one.
struct Legend<'a> {
    size: Vec2,
    entries: Vec<Entry<'a>>,
}

/// A name and where it is from the corner of the legend; the last can be how many there are
/// besides, where there is no room for them.
struct Entry<'a> {
    at: Vec2,
    of: Option<&'a LineLook>,
    name: std::sync::Arc<egui::Galley>,
}

impl<'a> Legend<'a> {
    fn of(p: &egui::Painter, row: &'a Row, look: &Look, pane: Vec2) -> Option<Legend<'a>> {
        let font = carbon::sans(carbon::LABEL);
        let t = carbon::tokens(look.dark);
        let set = |name: Name| p.layout_job(name.job_on(&font, t.text_primary, t.background));
        let around = LEGEND_SWATCH + LEGEND_PAD;
        // As much of the pane as it may take: all its width, if that is little.
        let whole = pane - Vec2::splat(2.0 * LEGEND_GAP);
        let wide = whole.x.min(240.0).max(0.7 * pane.x);
        let most = vec2(wide, whole.y) - Vec2::splat(2.0 * LEGEND_PAD);
        let lines = (most.y / LEGEND_ROW).floor().max(1.0) as usize;
        let room = (most.x - around).max(24.0);
        let mut names: Vec<(Option<&LineLook>, std::sync::Arc<egui::Galley>)> = Vec::new();
        for (recipe, of) in row.recipe.lines.iter().zip(&row.looks) {
            let own = look.names.get(&recipe.key).map(|n| n.trim()).filter(|n| !n.is_empty());
            let name = own.map_or_else(|| of.parts.said(look.called), Name::plain);
            names.push((Some(of), set(name.fitted(p.ctx(), &font, room))));
        }
        let widest = names.iter().map(|(_, g)| g.size().x).fold(0.0, f32::max).ceil();
        let column = around + widest;
        let columns = (((most.x + 2.0 * LEGEND_PAD) / (column + 2.0 * LEGEND_PAD)) as usize).max(1);
        if names.len() > lines * columns {
            let shown = lines * columns - 1;
            let more = names.len() - shown;
            names.truncate(shown);
            names.push((None, set(Name::plain(tr!("map-more", n = more)))));
        }
        let columns = names.len().div_ceil(lines);
        let rows = names.len().div_ceil(columns.max(1));
        let step = vec2(column + 2.0 * LEGEND_PAD, LEGEND_ROW);
        let place = |(n, (of, name))| Entry {
            at: Vec2::splat(LEGEND_PAD) + step * vec2((n / rows) as f32, (n % rows) as f32),
            of,
            name,
        };
        let inside = vec2(columns as f32 * step.x - 2.0 * LEGEND_PAD, rows as f32 * step.y);
        let some = !names.is_empty();
        some.then(|| Legend {
            size: inside + Vec2::splat(2.0 * LEGEND_PAD),
            entries: names.into_iter().enumerate().map(place).collect(),
        })
    }
}

// --- pinned cursors -----------------------------------------------------------------------------

/// What the pinned cursors say in a plot, and where; and where the labels of its highlights are.
#[derive(Clone, Default)]
struct Boxes {
    values: Vec<Rect>,
    times: Vec<Rect>,
    labels: Vec<Rect>,
}

/// A pinned cursor in one plot: its samples there, the one its crosshair is on, and the time of
/// that, as it is written.
struct Crossing {
    plot: usize,
    told: Vec<Told>,
    cross: usize,
    time: String,
    /// It is said here, not only under a plot further down.
    says_time: bool,
}

/// Where a pinned cursor is. The numbers of the time are under the last plot only: there the time
/// of it is, and in another at the foot of its pane, if it is another time than below.
fn crossings(
    pin: &Pin,
    placed: &[Placed<'_>],
    figures: &mut HashMap<RowId, Kept>,
    subject: &Subject,
    look: &Look,
) -> Vec<Crossing> {
    let mut out: Vec<Crossing> = Vec::new();
    for (plot, one) in placed.iter().enumerate().rev() {
        let Some(Kept { figure, lines, .. }) = figures.get_mut(&one.row.id) else { continue };
        let Row { recipe, looks, .. } = one.row;
        let of = |key: SeriesKey| recipe.lines.iter().position(|l| l.key == key);
        let says = |key: SeriesKey, y: f64| {
            let i = of(key);
            let unit = i.filter(|_| subject.units).map_or("", |i| &recipe.lines[i].unit);
            figure::line_of(i.map(|i| looks[i].colour_at(y, look.dark)), y, unit)
        };
        let wanted = lines.iter().filter(|(k, _)| pin.everywhere || *k == pin.key);
        let sampled: Vec<_> = wanted
            .filter_map(|&(k, line)| Some((k, line, recipe.lines[of(k)?].samples()?)))
            .collect();
        let told = figure::told_at(figure, sampled, pin.time, None, one.rect.min, &says);
        let Some(cross) = figure::crossed(&told, pin.time, 0.0, Some(pin.key)) else { continue };
        let [x0, x1, ..] = figure.view();
        let x = told[cross].1;
        let time = figure.axis_text(Axis::X, x, x0, x1);
        let time = time.unwrap_or_else(|_| text::time(x, !subject.clock));
        let says_time = out.last().is_none_or(|below| below.time != time);
        out.push(Crossing { plot, told, cross, time, says_time });
    }
    out
}

/// Paint the pinned cursors, and say where what they say is, plot by plot.
fn paint_pins(
    p: &egui::Painter,
    placed: &[Placed<'_>],
    figures: &mut HashMap<RowId, Kept>,
    subject: &Subject,
    look: &Look,
) -> Vec<Boxes> {
    let t = carbon::tokens(look.dark);
    let mut boxes = vec![Boxes::default(); placed.len()];
    if !look.pins {
        return boxes;
    }
    let pins = subject.pins.iter();
    let all: Vec<Crossing> =
        pins.flat_map(|pin| crossings(pin, placed, figures, subject, look)).collect();
    // All their lines first, or those of one would be over what another says.
    for Crossing { plot, told, cross, .. } in &all {
        let (pane, chrome) = (placed[*plot].pane(), &placed[*plot].scene.chrome);
        let inside = p.with_clip_rect(pane);
        cursor::crosshair(&inside, pane, told[*cross].2.at, figure::hairs_of(chrome));
    }
    for (plot, (one, boxes)) in placed.iter().zip(&mut boxes).enumerate() {
        let last = plot + 1 == placed.len();
        let pane = one.pane();
        let free = if last { pane } else { cursor::above_time(pane) };
        let inside = p.with_clip_rect(pane);
        let here = || all.iter().filter(|c| c.plot == plot);
        for Crossing { told, cross, .. } in here() {
            let notes: Vec<Note> = told.iter().map(|(.., n)| n.clone()).collect();
            let values = &mut boxes.values;
            let said = cursor::beside_samples(&inside, t, free, *cross, None, values, &notes);
            values.extend(said.iter().map(|b| b.rect));
        }
        let times = here().filter(|c| last || c.says_time);
        let times: Vec<_> = times.map(|c| (c.told[c.cross].2.at.x, c.time.clone())).collect();
        let said = if last {
            cursor::times(&p.with_clip_rect(one.rect), t, pane, one.rect, &times)
        } else {
            cursor::times_inside(&inside, t, pane, &times)
        };
        boxes.times.extend(said.iter().map(|b| b.rect));
    }
    boxes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_legend_hides_is_the_length_of_the_lines_in_it() {
        let rect = Rect::from_min_max(pos2(10.0, 10.0), pos2(20.0, 30.0));
        let of = |a: [f32; 2], b: [f32; 2]| within(rect, a.into(), b.into()).round();
        assert_eq!(of([0.0, 15.0], [100.0, 15.0]), 10.0);
        assert_eq!(of([12.0, 0.0], [12.0, 15.0]), 5.0);
        assert_eq!(of([12.0, 12.0], [15.0, 16.0]), 5.0);
        assert_eq!(of([0.0, 5.0], [100.0, 5.0]), 0.0);
        assert_eq!(of([5.0, 0.0], [5.0, 100.0]), 0.0);
        assert_eq!(of([0.0, 12.0], [9.0, 12.0]), 0.0);
        // Past a corner, not over it.
        assert_eq!(of([0.0, 12.0], [12.0, 0.0]), 0.0);
        assert_eq!(of([15.0, 15.0], [15.0, 15.0]), 0.0);
    }

    #[test]
    fn a_legend_is_in_the_corner_it_is_said_to_be_in() {
        let area = Rect::from_min_max(pos2(100.0, 50.0), pos2(300.0, 150.0));
        let at = |corner: Corner| corner.place(area, vec2(40.0, 20.0), 8.0).min;
        assert_eq!(at(Corner::TopLeft), pos2(108.0, 58.0));
        assert_eq!(at(Corner::TopRight), pos2(252.0, 58.0));
        assert_eq!(at(Corner::BottomLeft), pos2(108.0, 122.0));
        assert_eq!(at(Corner::BottomRight), pos2(252.0, 122.0));
    }
}
