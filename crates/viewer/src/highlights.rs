//! What highlight scripts found, marked where it is: a point with its label, a line across the
//! plot, a region. On the plots with the series it was found in, and, attached to time, on every
//! other and on the timeline; on the map they are [`crate::geo::highlights`].
//!
//! On a plot they are plotcore's references, on the axes of the line of their series: they go
//! where that is moved, scaled and converted to, and their labels are tags that keep off one
//! another. So they are the same in a picture.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, Rect, Ui, Vec2};
use plotcore::{Axis, Figure, Layer, MarkKind, ReferencePart, Scene};

use crate::app::App;
use crate::carbon::{self, Mark};
use crate::figure::rgba;
use crate::files::{FileId, SeriesKey};
use crate::geo::PathKey;
use crate::i18n::in_text;
use crate::names::Name;
use crate::pixels::{self, Pixels};
use crate::post::{Derived, Highlight, MadeOf, ScriptKind, Span};
use crate::slider::{Slider, STEP_INSET};
use crate::text;

/// How far from what is marked the pointer may be to be on it, in points.
const REACH: f64 = 5.0;
/// How wide a label may be: its note is cut to that, and said whole under the pointer.
const WIDEST: f64 = 220.0;
/// How much of its colour is over what is in a region.
const REGION: f64 = 0.14;

/// The highlights of one result, and how they come to be where they are on a plot.
#[derive(Clone, Debug)]
pub(crate) struct Group {
    pub of: FileId,
    all: Arc<[Highlight]>,
    /// The series whose axes they are read on; none, and only when they are matters.
    on: Option<SeriesKey>,
    /// They are over a heat map, which would hide what is under its lines.
    over: bool,
    /// An AI had a part in them, which each says.
    ai: bool,
    /// What those are drawn in that their script gives no colour, on a light ground and on a dark
    /// one.
    looks: [Mark; 2],
    /// A place of theirs in the plot's: multiplied by the first, and the second added.
    x: [f64; 2],
    y: [f64; 2],
}

impl PartialEq for Group {
    fn eq(&self, other: &Group) -> bool {
        let of = |g: &Group| (g.of, g.on, g.over, g.ai, g.looks, g.x, g.y);
        of(self) == of(other) && Arc::ptr_eq(&self.all, &other.all)
    }
}

impl Group {
    /// A label of theirs as it is written beside what it is of. There is no room for the AI label
    /// in it, so it is said in words.
    pub fn label<'a>(&self, text: &'a str) -> Cow<'a, str> {
        match self.ai && !text.is_empty() {
            true => format!("AI: {text}").into(),
            false => text.into(),
        }
    }

    /// What one of them is drawn in on a dark ground, or on a light one.
    pub fn look(&self, h: &Highlight, dark: bool) -> Mark {
        h.colour.map_or(self.looks[usize::from(dark)], |colour| colour.mark(dark))
    }

    /// Where one is on the plot: what it says of the axes that count.
    fn place(&self, h: &Highlight) -> (Option<Span>, Option<Span>) {
        let to = |[by, add]: [f64; 2]| move |v: f64| v * by + add;
        let y = h.y.filter(|_| self.on.is_some());
        (h.x.map(|x| x.map(to(self.x))), y.map(|y| y.map(to(self.y))))
    }

    /// Those that are at some time: which, what it says, and when.
    pub fn each(&self) -> impl Iterator<Item = ((FileId, usize), &Highlight, Span)> {
        let one = |(n, h)| Some(((self.of, n), h, self.place(h).0?));
        self.all.iter().enumerate().filter_map(one)
    }
}

/// The highlights of one result, as a list has them.
pub(crate) struct Listed {
    of: Group,
    /// The unit of what they are over, where that is not time.
    over: Option<String>,
    /// That of their values.
    unit: String,
    only_seconds: bool,
}

/// One of them in words.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    /// Where it is along x, and along y. Nothing for the one that it does not say.
    pub at: String,
    pub value: String,
    pub label: String,
    pub note: String,
    pub ink: Color32,
}

impl Listed {
    pub fn len(&self) -> usize {
        self.of.all.len()
    }

    /// Whether any of them has a label or a note.
    pub fn is_labelled(&self) -> bool {
        self.of.all.iter().any(|h| !h.label.is_empty() || !h.note.is_empty())
    }

    pub fn line(&self, n: usize, dark: bool) -> Option<Line> {
        let h = self.of.all.get(n)?;
        let (x, y) = self.of.place(h);
        let number = |v: f64, unit: &str| match unit {
            "" => text::number(v),
            unit => format!("{} {unit}", text::number(v)),
        };
        let along = |v: f64| match &self.over {
            None => text::time(v, self.only_seconds),
            Some(unit) => number(v, unit),
        };
        let written = |span: Option<Span>, one: &dyn Fn(f64) -> String| match span {
            None => String::new(),
            Some(Span::At(v)) => one(v),
            Some(Span::From(a, b)) => format!("{} … {}", one(a), one(b)),
        };
        Some(Line {
            at: written(x, &along),
            value: written(y, &|v| number(v, &self.unit)),
            label: in_text(&h.label).into_owned(),
            note: in_text(&h.note).into_owned(),
            ink: self.of.look(h, dark).ink,
        })
    }
}

impl App {
    /// The results whose highlights are shown.
    pub(crate) fn highlighting(&self) -> impl Iterator<Item = &Derived> {
        let results = self.post.results.iter();
        results.filter(|d| d.kind == ScriptKind::Highlight && d.shown && !d.highlights().is_empty())
    }

    /// The highlights of a plot with these series: those found in one of them, or in a group or a
    /// file that one is in, and with `timed` those attached to time.
    pub(crate) fn highlights_on(
        &self,
        members: &[SeriesKey],
        timed: bool,
        offsets: &HashMap<FileId, f64>,
    ) -> Vec<Group> {
        let over = members.iter().any(|&key| self.is_grid(key));
        let group = |d: &Derived| {
            let here = members.iter().any(|&key| self.is_within(key, d.source));
            // Of a group or a file they are at the times of all that is in there, and at no value
            // of any of it.
            let on = d.source.series().filter(|_| here);
            (here || (timed && d.attached())).then(|| self.group_of(d, on, over, offsets))?
        };
        self.highlighting().filter_map(group).collect()
    }

    /// The highlights of a result, on the axes that what they were found in is drawn on, and at
    /// the values of `on`.
    fn group_of(
        &self,
        d: &Derived,
        on: Option<SeriesKey>,
        over: bool,
        offsets: &HashMap<FileId, f64>,
    ) -> Option<Group> {
        let (x, y) = match d.source.series() {
            None => ([1.0, offsets.get(&d.source.file()).copied().unwrap_or(0.0)], [1.0, 0.0]),
            Some(source) => {
                let t = self.transform(source);
                let by = t.scale * self.conversion(source).map_or(1.0, |c| c.factor);
                // What is over a heat map is where that has its y, and not at one of its values.
                let y = match self.is_grid(source) {
                    true => [self.y_axis(source).by, 0.0],
                    false => [by, t.offset * by],
                };
                ([self.x_axis(source).by, self.time_shift(source, offsets)], y)
            }
        };
        Some(Group {
            of: d.id,
            all: d.all_highlights()?.clone(),
            on,
            over,
            ai: self.is_by_ai(d.id),
            looks: self.mark_looks(d.key()),
            x,
            y,
        })
    }

    /// The highlights of a result, to be written one below the other: where they are on its plot.
    pub(crate) fn highlights_listed(&self, id: FileId) -> Option<Listed> {
        let d = self.result(id)?;
        let on = d.source.series();
        let offsets = self.file_offsets(self.pane.align_starts);
        let x = on.map(|key| self.x_axis(key)).filter(|x| !x.time);
        Some(Listed {
            of: self.group_of(d, on, false, &offsets)?,
            over: x.map(|x| x.unit),
            unit: on.map(|key| self.y_axis(key).unit).unwrap_or_default(),
            only_seconds: self.settings.only_seconds,
        })
    }

    /// The highlights of a path, at its own times, which `offset` moves to those of the plots:
    /// of the series recorded on it, or of a group or a file with such a series, and those attached
    /// to time.
    pub(crate) fn highlights_on_path(
        &self,
        path: &PathKey,
        offset: f64,
        offsets: &HashMap<FileId, f64>,
    ) -> Vec<Group> {
        let group = |d: &Derived| {
            let here = || match d.source {
                MadeOf::Series(key) => {
                    let timed = self.kind_of(key) == ScriptKind::TimeSeries;
                    timed && self.path_of(key).as_ref() == Some(path)
                }
                of => self.was_on(of, path),
            };
            (d.attached() || here()).then_some(())?;
            let later = match d.source {
                MadeOf::Series(key) => self.time_shift(key, offsets),
                of => offsets.get(&of.file()).copied().unwrap_or(0.0),
            };
            Some(Group {
                of: d.id,
                all: d.all_highlights()?.clone(),
                on: None,
                over: false,
                ai: self.is_by_ai(d.id),
                looks: self.mark_looks(d.key()),
                x: [1.0, later - offset],
                y: [1.0, 0.0],
            })
        };
        self.highlighting().filter_map(group).collect()
    }

    /// Those attached to time, which the timeline marks.
    pub(crate) fn highlights_of_time(&self, offsets: &HashMap<FileId, f64>) -> Vec<Group> {
        self.highlights_on(&[], true, offsets)
    }

    /// What is said of a highlight under the pointer: its label, its note, and what found it.
    pub(crate) fn highlight_says(&self, (of, n): (FileId, usize)) -> Option<Name> {
        let d = self.result(of)?;
        let h = d.highlights().get(n)?;
        let source = match d.source {
            MadeOf::Series(key) => self.label(key),
            of => self.source_name(of),
        };
        let source = source.to_string();
        let (label, note) = (in_text(&h.label), in_text(&h.note));
        let lines = [&*label, &*note, d.name.as_str()];
        let lines: Vec<&str> = lines.into_iter().filter(|l| !l.is_empty()).collect();
        let found = Name::plain(lines.join("\n"));
        let found = if self.is_by_ai(d.id) { found.by_ai() } else { found };
        Some(found.with(&format!(" · {source}")))
    }
}

/// The references of a figure, by their numbers, in order: which highlight each is.
pub(crate) type Refs = Vec<(i32, (FileId, usize))>;

/// Mark these on a figure, and nothing else that was marked on it. Those of no series there are on
/// the axis of time: that of the figure, or of its line of `timed`.
pub(crate) fn put_on(
    f: &mut Figure,
    lines: &[(SeriesKey, i32)],
    groups: &[Group],
    timed: Option<SeriesKey>,
    dark: bool,
) -> Refs {
    let _ = f.clear_references();
    let mut out = Refs::new();
    for group in groups {
        let line = match group.on.or(timed) {
            None => None,
            Some(key) => match lines.iter().find(|(k, _)| *k == key) {
                Some((_, line)) => Some(*line),
                None => continue,
            },
        };
        for (n, h) in group.all.iter().enumerate() {
            let (x, y) = group.place(h);
            let look = (group.look(h, dark), carbon::tokens(dark).background);
            if let Some(id) = put(f, x, y, h, &group.label(&in_text(&h.label)), line, look) {
                if group.over {
                    let _ = f.set_reference_bool(id, "over", true);
                }
                out.push((id, (group.of, n)));
            }
        }
    }
    out
}

fn put(
    f: &mut Figure,
    x: Option<Span>,
    y: Option<Span>,
    h: &Highlight,
    label: &str,
    line: Option<i32>,
    (look, ground): (Mark, Color32),
) -> Option<i32> {
    const ALL: [f64; 2] = [f64::NEG_INFINITY, f64::INFINITY];
    let ends = |s: Option<Span>| match s {
        None => ALL,
        Some(Span::At(v)) => [v, v],
        Some(Span::From(a, b)) => [a, b],
    };
    let ink = rgba(look.ink, 1.0);
    let id = match (x, y) {
        (None, None) => return None,
        (Some(Span::At(x)), Some(Span::At(y))) => {
            let id = f.add_point(x, y, label).ok()?;
            let _ = f.set_reference_bool(id, "over", true);
            let _ = f.set_reference_number(id, "width", 2.0);
            // Its middle as the pane is: the line does not run through it.
            let _ = f.set_reference_colour(id, "fill", Some(rgba(ground, 0.6)));
            id
        }
        (Some(Span::At(x)), None) => f.add_rule(Axis::X, x, label).ok()?,
        (None, Some(Span::At(y))) => f.add_rule(Axis::Y, y, label).ok()?,
        _ => {
            let id = f.add_box(ends(x), ends(y), label).ok()?;
            let _ = f.set_reference_colour(id, "fill", Some(rgba(look.ink, REGION)));
            id
        }
    };
    let _ = f.set_reference_colour(id, "colour", Some(ink));
    let _ = f.set_reference_bool(id, "tag", true);
    let _ = f.set_reference_number(id, "labelWidth", WIDEST);
    let _ = f.set_reference_colour(id, "ground", Some(rgba(look.tag, 1.0)));
    let _ = f.set_reference_colour(id, "ink", Some(rgba(look.tag_ink, 1.0)));
    if !h.note.is_empty() {
        let _ = f.set_reference_text(id, "note", &in_text(&h.note));
    }
    if let Some(line) = line {
        let _ = f.set_reference_number(id, "line", f64::from(line));
    }
    Some(id)
}

/// The highlight at `local`, from the figure's corner, and whether that is on its label.
pub(crate) fn at(f: &mut Figure, refs: &Refs, local: Vec2) -> Option<((FileId, usize), bool)> {
    let (id, part) = f.reference_at(f64::from(local.x), f64::from(local.y), REACH)?;
    let i = refs.binary_search_by_key(&id, |(id, _)| *id).ok()?;
    (part != ReferencePart::Inside).then_some((refs[i].1, part == ReferencePart::Tag))
}

/// Where in a scene the labels are: what plotcore fills over the lines.
pub(crate) fn labels(scene: &Scene) -> impl Iterator<Item = Rect> + '_ {
    let over = scene.over.iter().filter(|m| m.layer == Layer::Data && m.kind == MarkKind::Box);
    over.map(|m| {
        let at = |x: f64, y: f64| egui::pos2(x as f32, y as f32);
        Rect::from_two_pos(at(m.x0, m.y0), at(m.x1, m.y1))
    })
}

/// Say what is under the pointer, at it, over everything else.
pub(crate) fn say(ui: &Ui, app: &App, which: (FileId, usize)) {
    if let Some(name) = app.highlight_says(which) {
        carbon::hint_at_pointer(ui, egui::Id::unique("highlight"), &name);
    }
}

/// Mark on the timeline when they are: a line for a moment and a band for a stretch, inside of
/// the track, whose edges are its window's.
pub(crate) fn paint_times(ui: &Ui, slider: &Slider, groups: &[Group]) -> Vec<Rect> {
    let (dark, px) = (carbon::of(ui).dark, Pixels::of(ui));
    let [e0, e1] = slider.whole;
    let across = |r: Rect| Rect::from_x_y_ranges(r.x_range(), slider.track.y_range());
    let inner = |r: Rect| across(r).shrink2(Vec2::new(0.0, px.wide(STEP_INSET - 1.0)));
    let mut bands: Vec<(Color32, Rect)> = Vec::new();
    let mut lines: Vec<(Color32, Rect)> = Vec::new();
    for group in groups {
        let from = lines.len();
        for (_, h, span) in group.each() {
            let ink = group.look(h, dark).ink;
            match span {
                Span::At(at) if at >= e0 && at <= e1 => {
                    lines.push((ink, inner(slider.marked([at, at], false))));
                }
                Span::From(a, b) if b >= e0 && a <= e1 => {
                    bands.push((ink, inner(slider.marked([a.max(e0), b.min(e1)], true))));
                }
                _ => {}
            }
        }
        // Ten thousand of them are as many lines as the track has pixels.
        let mut own = lines.split_off(from);
        own.sort_by(|(_, a), (_, b)| a.left().total_cmp(&b.left()));
        own.dedup_by_key(|(_, r)| r.left());
        lines.extend(own);
    }
    // No stretch is over a moment of others. Those in one colour that follow one another are one
    // shape.
    for (all, part) in [(&bands, 0.4), (&lines, 1.0)] {
        for run in all.chunk_by(|a, b| a.0 == b.0) {
            let ink = run[0].0.gamma_multiply(part);
            pixels::fill(ui.painter(), run.iter().map(|(_, r)| *r), ink);
        }
    }
    bands.into_iter().chain(lines).map(|(_, r)| r).collect()
}

/// A label as it is on the map, a tag as plotcore draws those of the plots: its text, and how
/// large it is.
pub(crate) fn tag(p: &egui::Painter, label: &str) -> (Arc<egui::Galley>, Vec2) {
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(),
        carbon::sans(carbon::LABEL),
        Color32::PLACEHOLDER,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(WIDEST as f32);
    let text = p.layout_job(job);
    let size = text.size() + Vec2::new(12.0, 4.0);
    (text, size.ceil())
}

pub(crate) fn paint_tag(p: &egui::Painter, look: Mark, rect: Rect, text: Arc<egui::Galley>) {
    p.rect_filled(rect, 0.0, look.tag);
    carbon::paint_centred(p, rect.left() + 6.0, rect.center().y, text, 0.0, look.tag_ink);
}

/// What a highlight is called where there is room for few words: its label, or its note.
pub(crate) fn short(h: &Highlight) -> Cow<'_, str> {
    in_text(if h.label.is_empty() { &h.note } else { &h.label })
}
