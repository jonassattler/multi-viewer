//! What a model says, drawn: it writes Markdown. Paragraphs, headings, lists, code and tables, in
//! the viewer's own fonts, to be selected and copied.
//!
//! Nothing in it is ever loaded. A picture is only named, as one that is fetched tells the server it
//! is on whatever is in its address; and a link says where it goes, and is opened by a click alone.

use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::carbon::{self, Hint, Icon, Tokens};
use crate::tr;

/// A piece of text that looks the same throughout.
#[derive(Clone, Debug, Default, PartialEq)]
struct Run {
    text: String,
    bold: bool,
    italic: bool,
    code: bool,
    strike: bool,
    /// Where a click goes.
    link: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum What {
    /// Of this size.
    Text(Vec<Run>, f32),
    Code {
        language: String,
        text: String,
    },
    Table {
        aligns: Vec<Align>,
        rows: Vec<Vec<Vec<Run>>>,
    },
    Rule,
}

#[derive(Clone, Debug, PartialEq)]
struct Block {
    /// In how many lists it is, or quotes.
    depth: usize,
    /// What a list has before it.
    marker: Option<String>,
    what: What,
}

type Table = (Vec<Align>, Vec<Vec<Vec<Run>>>);

/// What a text says.
fn parse(text: &str) -> Vec<Block> {
    let mut read = Reader::default();
    for event in Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH) {
        read.event(event);
    }
    read.flush();
    read.blocks
}

#[derive(Default)]
struct Reader {
    blocks: Vec<Block>,
    runs: Vec<Run>,
    /// How the text looks that comes now.
    now: Run,
    bold: usize,
    italic: usize,
    size: Option<f32>,
    /// The lists it is in: the number of what comes next, where they have numbers.
    lists: Vec<Option<u64>>,
    quotes: usize,
    marker: Option<String>,
    code: Option<(String, String)>,
    table: Option<Table>,
}

impl Reader {
    fn put(&mut self, what: What) {
        let depth = self.lists.len() + self.quotes;
        self.blocks.push(Block { depth, marker: self.marker.take(), what });
    }

    fn flush(&mut self) {
        let runs = std::mem::take(&mut self.runs);
        if runs.iter().any(|run| !run.text.trim().is_empty()) {
            let size = self.size.unwrap_or(carbon::BODY);
            self.put(What::Text(runs, size));
        }
    }

    fn text(&mut self, text: &str) {
        if let Some((_, code)) = &mut self.code {
            code.push_str(text);
            return;
        }
        let run = Run {
            text: text.to_owned(),
            bold: self.bold > 0,
            italic: self.italic > 0,
            ..self.now.clone()
        };
        self.runs.push(run);
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => self.text(&text),
            Event::Code(text) => {
                self.now.code = true;
                self.text(&text);
                self.now.code = false;
            }
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.text("\n"),
            Event::Rule => {
                self.flush();
                self.put(What::Rule);
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { level, .. } => {
                self.flush();
                self.bold += 1;
                self.size = Some(match level {
                    HeadingLevel::H1 => 18.0,
                    HeadingLevel::H2 => 16.0,
                    _ => carbon::BODY,
                });
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quotes += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let language = match kind {
                    CodeBlockKind::Fenced(name) => {
                        name.split_whitespace().next().unwrap_or("").into()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((language, String::new()));
            }
            Tag::List(first) => {
                self.flush();
                self.lists.push(first);
            }
            Tag::Item => {
                self.flush();
                self.marker = Some(match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => "–".to_owned(),
                });
            }
            Tag::Table(aligns) => {
                self.flush();
                let align = |a: &Alignment| match a {
                    Alignment::Right => Align::Max,
                    Alignment::Center => Align::Center,
                    Alignment::Left | Alignment::None => Align::Min,
                };
                self.table = Some((aligns.iter().map(align).collect(), Vec::new()));
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some((_, rows)) = &mut self.table {
                    rows.push(Vec::new());
                }
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.now.strike = true,
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                self.now.link = Some(dest_url.into_string());
            }
            Tag::HtmlBlock => self.flush(),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.bold = self.bold.saturating_sub(1);
                self.size = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quotes = self.quotes.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                if let Some((language, text)) = self.code.take() {
                    self.put(What::Code { language, text: text.trim_end().to_owned() });
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.flush();
                self.marker = None;
            }
            TagEnd::TableCell => {
                let runs = std::mem::take(&mut self.runs);
                if let Some(row) = self.table.as_mut().and_then(|(_, rows)| rows.last_mut()) {
                    row.push(runs);
                }
            }
            TagEnd::Table => {
                if let Some((aligns, rows)) = self.table.take() {
                    self.put(What::Table { aligns, rows });
                }
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.now.strike = false,
            TagEnd::Link | TagEnd::Image => self.now.link = None,
            _ => {}
        }
    }
}

/// How far what is in a list is from its edge.
const INDENT: f32 = 18.0;
const GAP: f32 = 8.0;

/// Draw a text as wide as there is room.
pub fn show(ui: &mut Ui, text: &str) {
    let blocks = parse(text);
    ui.spacing_mut().item_spacing.y = 0.0;
    let left = ui.cursor().left();
    let width = ui.available_width();
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            // What is in a list is closer together than what is not.
            let close = block.marker.is_some() && blocks[i - 1].depth > 0;
            ui.add_space(if close { GAP / 2.0 } else { GAP });
        }
        let inset = (INDENT * block.depth as f32).min(width / 2.0);
        let top = ui.cursor().top();
        if let Some(marker) = &block.marker {
            // Set as the text beside it is, to be on one line with that.
            let run = Run { text: marker.clone(), ..Run::default() };
            let (marker, _) = job(carbon::of(ui), &[run], carbon::BODY);
            let marker = ui.fonts_mut(|f| f.layout_job(marker));
            let at = egui::pos2(left + inset - INDENT, top);
            ui.painter().galley(at, marker, Color32::PLACEHOLDER);
        }
        let room =
            Rect::from_min_size(egui::pos2(left + inset, top), Vec2::new(width - inset, 0.0));
        let within = egui::UiBuilder::new().max_rect(room).id_salt(i);
        ui.scope_builder(within, |ui| match &block.what {
            What::Text(runs, size) => {
                text_of(ui, runs, *size, room.width(), Align::Min);
            }
            What::Code { language, text } => code(ui, language, text),
            What::Table { aligns, rows } => table(ui, aligns, rows),
            What::Rule => {
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(room.width(), 9.0), Sense::hover());
                let line = Stroke::new(1.0, carbon::of(ui).border_subtle_01);
                ui.painter().hline(rect.x_range(), rect.center().y, line);
            }
        });
    }
}

/// The text of some runs, and which of its characters go where.
fn job(t: &Tokens, runs: &[Run], size: f32) -> (LayoutJob, Vec<(std::ops::Range<usize>, String)>) {
    let mut job = LayoutJob::default();
    let mut links = Vec::new();
    let mut at = 0;
    for run in runs {
        let mut font = match (run.code, run.bold) {
            (true, _) => carbon::mono(size - 1.0),
            (_, true) => carbon::semibold(size),
            _ => carbon::sans(size),
        };
        if run.italic {
            font = carbon::italic(&font);
        }
        let mut format = TextFormat::simple(font, t.text_primary);
        format.line_height = Some((size * 1.43).round());
        format.valign = Align::Center;
        if run.code {
            format.background = t.layer_accent_01;
        }
        if run.strike {
            format.strikethrough = Stroke::new(1.0, t.text_primary);
        }
        let n = run.text.chars().count();
        if let Some(link) = &run.link {
            format.color = t.link_primary;
            format.underline = Stroke::new(1.0, t.link_primary);
            links.push((at..at + n, link.clone()));
        }
        at += n;
        job.append(&run.text, 0.0, format);
    }
    (job, links)
}

/// Whether a click may open this: what is on the web, and no file or program on this computer.
fn opens(link: &str) -> bool {
    let link = link.to_ascii_lowercase();
    link.starts_with("https://") || link.starts_with("http://")
}

/// Some text, wrapped at `width`; how much room it took.
fn text_of(ui: &mut Ui, runs: &[Run], size: f32, width: f32, align: Align) -> Rect {
    let (mut job, links) = job(carbon::of(ui), runs, size);
    job.wrap.max_width = width;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let sense = if links.is_empty() { Sense::hover() } else { Sense::click() };
    let room = galley.size();
    let left = match align {
        Align::Max => width - room.x,
        Align::Center => (width - room.x) / 2.0,
        Align::Min => 0.0,
    };
    let at = ui.cursor().min + Vec2::new(left.max(0.0), 0.0);
    let label = egui::Label::new(galley.clone()).selectable(true).sense(sense);
    let response = ui.put(Rect::from_min_size(at, room), label);
    let link = response.hover_pos().and_then(|pointer| {
        let on = pointer - response.rect.min;
        let char = galley.cursor_from_pos(on);
        // Beside the end of a line is not on it.
        let near = galley.pos_from_cursor(char);
        let is = (near.center().x - on.x).abs() < size && near.y_range().contains(on.y);
        let char = usize::from(char.index);
        links.into_iter().find(|(range, _)| is && range.start <= char && char <= range.end)
    });
    if let Some((_, link)) = link {
        if opens(&link) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if response.clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&link));
            }
        }
        response.hint(link);
    }
    Rect::from_min_size(at, room)
}

/// A program, or whatever else is to be seen as it is, with a button that copies it. Python is in
/// colours.
pub fn code(ui: &mut Ui, language: &str, text: &str) {
    let t = carbon::of(ui);
    let fill = ui.visuals().widgets.inactive.weak_bg_fill;
    let frame = egui::Frame::new().fill(fill).corner_radius(CornerRadius::ZERO);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (head, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
        let name = carbon::sans(carbon::LABEL);
        let at = head.left_center() + Vec2::new(8.0, 0.0);
        ui.painter().text(at, egui::Align2::LEFT_CENTER, language, name, t.text_helper);
        let copy = head.with_min_x(head.right() - 24.0);
        if carbon::icon_button_at(ui, copy, ui.scope_id().with("copy"), Icon::Copy)
            .hint(tr!("ai-copy.hint"))
            .clicked()
        {
            ui.ctx().copy_text(text.to_owned());
        }
        let area = egui::ScrollArea::horizontal().id_salt("code").auto_shrink([false, true]);
        area.show(ui, |ui| {
            let margin = Margin { left: 8, right: 8, top: 0, bottom: 8 };
            egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                let font = carbon::mono(carbon::LABEL);
                let text: egui::WidgetText = match crate::code::is_python(language) {
                    true => crate::code::python(ui, ui.scope_id(), text, &font).into(),
                    false => RichText::new(text).font(font).color(t.text_primary).into(),
                };
                let label = egui::Label::new(text).selectable(true);
                ui.add(label.wrap_mode(egui::TextWrapMode::Extend));
            });
        });
    });
}

/// How wide the columns of a table are: as wide as what is in them where there is the room, and else
/// those that need little have that, and the others share the rest.
fn columns(wish: &[f32], room: f32) -> Vec<f32> {
    if wish.iter().sum::<f32>() <= room {
        return wish.to_vec();
    }
    let mut order: Vec<usize> = (0..wish.len()).collect();
    order.sort_by(|&a, &b| wish[a].total_cmp(&wish[b]));
    let mut out = vec![0.0; wish.len()];
    let mut left = room;
    for (i, &column) in order.iter().enumerate() {
        let share = left / (order.len() - i) as f32;
        out[column] = wish[column].min(share);
        left -= out[column];
    }
    // A column that a word has no room in is of no use: the table is wider than the chat then.
    out.iter().zip(wish).map(|(&w, &wish)| w.max(wish.min(72.0))).collect()
}

const CELL: Vec2 = Vec2::new(8.0, 5.0);

fn table(ui: &mut Ui, aligns: &[Align], rows: &[Vec<Vec<Run>>]) {
    let t = carbon::of(ui);
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    if n == 0 {
        return;
    }
    let bold = |cell: &[Run]| -> Vec<Run> {
        cell.iter().map(|run| Run { bold: true, ..run.clone() }).collect()
    };
    let wide = |ui: &Ui, runs: &[Run]| {
        let (mut job, _) = job(t, runs, carbon::BODY);
        job.wrap.max_width = f32::INFINITY;
        ui.fonts_mut(|f| f.layout_job(job)).size().x.ceil() + 1.0
    };
    let mut wish = vec![0.0f32; n];
    for (i, row) in rows.iter().enumerate() {
        for (column, cell) in row.iter().enumerate() {
            let is = if i == 0 { wide(ui, &bold(cell)) } else { wide(ui, cell) };
            wish[column] = wish[column].max(is + 2.0 * CELL.x);
        }
    }
    let widths = columns(&wish, ui.available_width());
    let all: f32 = widths.iter().sum();
    let area = egui::ScrollArea::horizontal().id_salt("table").auto_shrink([false, true]);
    area.show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        for (i, row) in rows.iter().enumerate() {
            let ground = ui.painter().add(egui::Shape::Noop);
            let top = ui.cursor().min;
            let mut bottom = top.y;
            let mut x = top.x;
            for (column, width) in widths.iter().enumerate() {
                let empty = Vec::new();
                let cell = row.get(column).unwrap_or(&empty);
                let cell = if i == 0 { &bold(cell) } else { cell };
                let at = egui::pos2(x, top.y) + CELL;
                let size = Vec2::new(width - 2.0 * CELL.x, 0.0);
                let room = egui::UiBuilder::new()
                    .max_rect(Rect::from_min_size(at, size))
                    .id_salt((i, column));
                let mut within = ui.new_child(room);
                let align = aligns.get(column).copied().unwrap_or(Align::Min);
                let took = text_of(&mut within, cell, carbon::BODY, size.x, align);
                bottom = bottom.max(took.bottom() + CELL.y);
                x += width;
            }
            let rect = Rect::from_min_max(top, egui::pos2(top.x + all, bottom));
            ui.allocate_rect(rect, Sense::hover());
            let fill = if i == 0 { t.layer_accent_01 } else { Color32::TRANSPARENT };
            ui.painter().set(ground, egui::Shape::rect_filled(rect, CornerRadius::ZERO, fill));
            let line = Stroke::new(1.0, t.border_subtle_01);
            ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, line);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(runs: &[Run]) -> String {
        runs.iter().map(|run| run.text.as_str()).collect()
    }

    #[test]
    fn what_a_model_writes_is_taken_apart() {
        let text = "## Found\n\nThe **largest** is at `1.23 s`,\nsee [here](https://a.b/c).\n\n\
                    1. one\n2. two\n   - deep\n\n```python\nx = 1\n```\n\n\
                    | t | v |\n|--:|---|\n| 1 | a *b* |\n\n---\n<b>no</b>";
        let blocks = parse(text);
        let What::Text(runs, size) = &blocks[0].what else { panic!("{blocks:?}") };
        assert_eq!((plain(runs).as_str(), runs[0].bold, *size), ("Found", true, 16.0));
        let What::Text(runs, _) = &blocks[1].what else { panic!("{blocks:?}") };
        assert_eq!(plain(runs), "The largest is at 1.23 s, see here.");
        assert!(runs[1].bold && !runs[0].bold && runs[3].code);
        assert_eq!(runs.iter().find_map(|r| r.link.as_deref()), Some("https://a.b/c"));
        let lists: Vec<_> =
            blocks[2..5].iter().map(|b| (b.depth, b.marker.as_deref().unwrap())).collect();
        assert_eq!(lists, [(1, "1."), (1, "2."), (2, "–")]);
        assert_eq!(blocks[5].what, What::Code { language: "python".into(), text: "x = 1".into() });
        let What::Table { aligns, rows } = &blocks[6].what else { panic!("{blocks:?}") };
        assert_eq!((aligns.as_slice(), rows.len()), (&[Align::Max, Align::Min][..], 2));
        assert_eq!((plain(&rows[0][1]), plain(&rows[1][1])), ("v".into(), "a b".into()));
        assert_eq!(blocks[7].what, What::Rule);
        // HTML is no more than its text.
        let What::Text(runs, _) = &blocks[8].what else { panic!("{blocks:?}") };
        assert_eq!(plain(runs), "<b>no</b>");
    }

    #[test]
    fn what_is_still_being_written_is_no_trouble() {
        let text = "# A\n\n- **b\n  1. `c\n\n| a | b |\n|---|\n\n```\nx\n\n[l](http://";
        for (at, _) in text.char_indices() {
            parse(&text[..at]);
        }
        let What::Code { text, .. } = &parse("```\nx = 1\ny").last().unwrap().what.clone() else {
            panic!("it is code from its beginning on")
        };
        assert_eq!(text, "x = 1\ny");
    }

    #[test]
    fn columns_share_the_room_there_is() {
        assert_eq!(columns(&[50.0, 60.0], 200.0), [50.0, 60.0]);
        assert_eq!(columns(&[50.0, 500.0, 300.0], 350.0), [50.0, 150.0, 150.0]);
        assert_eq!(columns(&[500.0, 500.0], 100.0), [72.0, 72.0]);
    }

    #[test]
    fn only_what_is_on_the_web_is_opened() {
        assert!(opens("HTTPS://example.com") && opens("http://localhost"));
        assert!(!opens("file:///etc/passwd") && !opens("javascript:alert(1)") && !opens("/bin/sh"));
    }
}
