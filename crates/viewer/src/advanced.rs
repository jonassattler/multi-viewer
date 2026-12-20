//! Options ▸ Advanced. Its one tab has the search terms of the user's own: what channels are
//! called that are a time or a position, beside the names the viewer knows.
//!
//! A term is a regular expression that is found anywhere in a name, in capitals or not. Where a
//! position is the sum of several channels there is a term for each of them. What is found for a
//! time is taken for it when a file is opened; what is found for a position is picked already in
//! the dialog that asks for one ([`crate::geo::dialog`]).

use egui::{vec2, Rect, RichText, Ui};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::carbon::{self, Button, Hint, Icon};
use crate::geo::Kind;

/// The terms as they are written.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchTerms {
    pub time: String,
    /// Of a position there is one for each of the channels that are added up.
    pub latitude: Vec<String>,
    pub longitude: Vec<String>,
    pub x: Vec<String>,
    pub y: Vec<String>,
}

/// What of a position terms are for: the kind of it, and its axis, 0 for x.
pub type Part = (Kind, usize);

/// In the order of the dialog.
pub const PARTS: [(Part, &str); 4] = [
    ((Kind::LatLon, 1), "Latitude"),
    ((Kind::LatLon, 0), "Longitude"),
    ((Kind::Plane, 0), "X"),
    ((Kind::Plane, 1), "Y"),
];

impl SearchTerms {
    pub fn part(&self, part: Part) -> &Vec<String> {
        match part {
            (Kind::LatLon, 0) => &self.longitude,
            (Kind::LatLon, _) => &self.latitude,
            (Kind::Plane, 0) => &self.x,
            (Kind::Plane, _) => &self.y,
        }
    }

    pub fn part_mut(&mut self, part: Part) -> &mut Vec<String> {
        match part {
            (Kind::LatLon, 0) => &mut self.longitude,
            (Kind::LatLon, _) => &mut self.latitude,
            (Kind::Plane, 0) => &mut self.x,
            (Kind::Plane, _) => &mut self.y,
        }
    }

    /// Without those that say nothing.
    fn trimmed(mut self) -> SearchTerms {
        self.time = self.time.trim().to_owned();
        for (part, _) in PARTS {
            let of = self.part_mut(part);
            of.iter_mut().for_each(|term| *term = term.trim().to_owned());
            of.retain(|term| !term.is_empty());
        }
        self
    }

    /// Ready to be searched with. What cannot be read -- only a file edited by hand has that -- is
    /// left out, and with it what it would have been added to.
    pub fn read(&self) -> Terms {
        let all = |part| {
            let written = self.part(part).iter().filter(|term| !term.trim().is_empty());
            written.map(|term| read(term).ok()).collect::<Option<Vec<_>>>().unwrap_or_default()
        };
        let time = Some(&self.time).filter(|term| !term.trim().is_empty());
        Terms {
            time: time.and_then(|term| read(term).ok()),
            degrees: [0, 1].map(|axis| all((Kind::LatLon, axis))),
            plane: [0, 1].map(|axis| all((Kind::Plane, axis))),
        }
    }
}

/// A term as it is searched with, or what is wrong with it.
fn read(term: &str) -> Result<Regex, String> {
    let made = RegexBuilder::new(term.trim()).case_insensitive(true).build();
    made.map_err(|e| match e {
        regex::Error::CompiledTooBig(_) => "it stands for too much".to_owned(),
        // It shows where, in several lines; the last one says what.
        e => {
            let says = e.to_string();
            let last = says.lines().last().unwrap_or_default().trim();
            last.trim_start_matches("error: ").to_owned()
        }
    })
}

/// The terms, ready to be searched with.
#[derive(Clone, Debug, Default)]
pub struct Terms {
    pub time: Option<Regex>,
    degrees: [Vec<Regex>; 2],
    plane: [Vec<Regex>; 2],
}

impl Terms {
    /// Those of x and of y of a kind of position.
    pub fn of(&self, kind: Kind) -> &[Vec<Regex>; 2] {
        match kind {
            Kind::LatLon => &self.degrees,
            Kind::Plane => &self.plane,
        }
    }
}

// --- the dialog ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    SearchTerms,
}

/// What is written in the dialog until it is applied.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    tab: Tab,
    pub terms: SearchTerms,
}

impl Draft {
    pub fn new(terms: &SearchTerms) -> Draft {
        Draft { tab: Tab::default(), terms: terms.clone() }
    }
}

/// Where the dialog drew its widgets last frame, for the self-test.
#[derive(Clone, Debug, Default)]
pub struct Geom {
    pub rect: Option<Rect>,
    pub tabs: Vec<Rect>,
    pub time: Option<Rect>,
    /// The fields of each of [`PARTS`], and what adds another to them.
    pub parts: Vec<(Vec<Rect>, Rect)>,
    /// What is said to be wrong.
    pub wrong: Vec<String>,
    pub discard: Option<Rect>,
    pub apply: Option<Rect>,
}

const MODAL_W: f32 = 640.0;
const NAME_W: f32 = 96.0;
const FIELD_H: f32 = 32.0;
/// What of the dialog is not its fields: in a window too short for both, those scroll.
const AROUND: f32 = 250.0;

/// Options ▸ Advanced: a dialog over everything else. The terms once they are to be applied,
/// and None in their place when they are to be thrown away.
pub fn window(
    ctx: &egui::Context,
    draft: &mut Draft,
    geom: &mut Geom,
) -> Option<Option<SearchTerms>> {
    let mut answer = None;
    let modal = carbon::modal(ctx, "advanced", MODAL_W, |ui| {
        carbon::modal_body(ui, "Advanced", |ui| {
            let tabs = [(Tab::SearchTerms, "Additional Search Terms")];
            geom.tabs = carbon::tabs(ui, &mut draft.tab, &tabs);
            ui.add_space(4.0);
            let most = (ui.ctx().content_rect().height() - AROUND).max(80.0);
            egui::ScrollArea::vertical().max_height(most).show(ui, |ui| match draft.tab {
                Tab::SearchTerms => fields(ui, &mut draft.terms, geom),
            });
        });
        let buttons = [
            (Button::secondary("Discard"), true),
            (Button::primary("Apply"), geom.wrong.is_empty()),
        ];
        let [discard, apply] = carbon::button_row(ui, MODAL_W, buttons);
        (geom.discard, geom.apply) = (Some(discard.rect), Some(apply.rect));
        if discard.clicked() {
            answer = Some(None);
        }
        if apply.clicked() {
            answer = Some(Some(draft.terms.clone().trimmed()));
        }
    });
    geom.rect = Some(modal.response.rect);
    if modal.is_top_modal && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        answer = Some(None);
    }
    answer
}

fn fields(ui: &mut Ui, terms: &mut SearchTerms, geom: &mut Geom) {
    let t = carbon::of(ui);
    let about = "What channels are called in your files that are a time or a position, beside the \
                 names the viewer knows. Each is a regular expression that is found anywhere in a \
                 name, in capitals or not: GPS_B|Breite finds either, ^t$ only t itself.";
    ui.label(RichText::new(about).size(carbon::LABEL).color(t.text_helper));
    ui.add_space(4.0);
    let heading = |ui: &mut Ui, text: &str, says: &str| {
        ui.add_space(4.0);
        ui.label(RichText::new(text).font(carbon::semibold(carbon::BODY)));
        ui.label(RichText::new(says).size(carbon::LABEL).color(t.text_helper));
    };
    heading(
        ui,
        "Time",
        "For Parquet and HDF5 files, when they are opened. Others say it themselves.",
    );
    let name = "Time";
    geom.time = Some(row(ui, (name, 0), &mut terms.time, true, geom, |_| {}));
    heading(
        ui,
        "Position",
        "Picked already where a position is asked for. Where it is the sum of several channels, \
         add a field for each of them.",
    );
    for (part, name) in PARTS {
        let of = terms.part_mut(part);
        if of.is_empty() {
            of.push(String::new());
        }
        let (mut rects, mut add) = (Vec::new(), Rect::NOTHING);
        let (mut more, mut gone) = (false, None);
        let many = of.len();
        for (i, term) in of.iter_mut().enumerate() {
            rects.push(row(ui, (name, i), term, i == 0, geom, |ui| {
                if i == 0 {
                    let button = carbon::icon_button(ui, Icon::Add, FIELD_H);
                    add = button.rect;
                    let hint = format!("Add another channel, whose values are added to the {name}");
                    more = button.hint(hint).clicked();
                }
                if many > 1 {
                    let button = carbon::icon_button(ui, Icon::Close, FIELD_H);
                    if button.hint("Leave this channel out").clicked() {
                        gone = Some(i);
                    }
                }
            }));
        }
        if let Some(i) = gone {
            of.remove(i);
        }
        if more {
            of.push(String::new());
        }
        geom.parts.push((rects, add));
    }
}

/// A term's field, its name before the first of several and `after` it what else there is; and
/// under it what is wrong with it. Where the field is.
fn row(
    ui: &mut Ui,
    (name, i): (&'static str, usize),
    term: &mut String,
    first: bool,
    geom: &mut Geom,
    after: impl FnOnce(&mut Ui),
) -> Rect {
    let t = carbon::of(ui);
    let mut at = Rect::NOTHING;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (rect, _) = ui.allocate_exact_size(vec2(NAME_W, FIELD_H), egui::Sense::hover());
        let says = if first { name } else { "+" };
        let align = if first { egui::Align2::LEFT_CENTER } else { egui::Align2::RIGHT_CENTER };
        let from = if first { rect.left_center() } else { rect.right_center() - vec2(8.0, 0.0) };
        ui.painter().text(from, align, says, carbon::sans(carbon::BODY), t.text_secondary);
        let width = ui.available_width() - 2.0 * (FIELD_H + 4.0);
        let field = carbon::text_field(ui, term, ("term", name, i), "", vec2(width, FIELD_H));
        at = field.rect;
        let says = if i == 0 { name.to_owned() } else { format!("{name}, channel {}", i + 1) };
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &says));
        after(ui);
    });
    if let Some(why) = Some(&*term).filter(|s| !s.trim().is_empty()).and_then(|s| read(s).err()) {
        ui.horizontal(|ui| {
            ui.add_space(NAME_W + 4.0);
            let says = format!("No regular expression: {why}");
            ui.label(RichText::new(&says).size(carbon::LABEL).color(t.text_error));
            geom.wrong.push(says);
        });
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_are_found_anywhere_and_in_capitals_or_not() {
        let terms = SearchTerms {
            time: " clk|uhr ".into(),
            latitude: vec!["b_deg".into(), "b_rest".into()],
            ..SearchTerms::default()
        };
        let read = terms.read();
        let time = read.time.unwrap();
        assert!(time.is_match("ECU_CLK") && time.is_match("Uhrzeit") && !time.is_match("speed"));
        let [x, y] = read_of(&terms, Kind::LatLon);
        assert_eq!((x, y), (0, 2));
        assert_eq!(read_of(&terms, Kind::Plane), [0, 0]);
        // A part that cannot be read takes what it is added to with it.
        let broken = SearchTerms { latitude: vec!["b_deg".into(), "(".into()], ..terms };
        assert_eq!(read_of(&broken, Kind::LatLon), [0, 0]);
    }

    fn read_of(terms: &SearchTerms, kind: Kind) -> [usize; 2] {
        terms.read().of(kind).each_ref().map(Vec::len)
    }

    #[test]
    fn what_is_wrong_with_a_term_is_said_in_a_line() {
        let why = read("GPS(").unwrap_err();
        assert!(why.contains("unclosed group") && !why.contains('\n'), "{why}");
        assert!(read("GPS").is_ok());
    }

    #[test]
    fn empty_terms_are_not_kept() {
        let terms = SearchTerms {
            x: vec!["".into(), " east ".into(), "  ".into()],
            y: vec!["".into()],
            ..SearchTerms::default()
        };
        let kept = terms.trimmed();
        assert_eq!((kept.x, kept.y), (vec!["east".to_owned()], vec![]));
    }
}
