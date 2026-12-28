//! What files and series are called: by the name they have, and by the alias the user gave them or
//! their file has for them, which is always set in italics and before the name, `Alias • Name`. And what of that a legend
//! says ([`Legend`]), which Options and the Export window set.

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Context, FontId};
use serde::{Deserialize, Serialize};
use tsmodel::SeriesInfo;

use crate::app::App;
use crate::carbon;
use crate::colourmap::on_top_of;
use crate::files::{FileId, OpenFile, SeriesKey};
use crate::i18n::Piece;
use crate::post::{MadeOf, ScriptKind};
use crate::search::Pattern;
use crate::text;
use crate::tr;
use crate::units;

/// Between an alias and the name it stands for.
const APART: &str = " • ";
/// Between a file, the groups in it, and a series of those.
pub(crate) const WITHIN: &str = " › ";

/// A text in which some is an alias, and in italics wherever it is shown; and some is what a script
/// is called, in the colour of what that makes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Name {
    text: String,
    /// Which of its bytes are, in order.
    aliases: Vec<Range<usize>>,
    /// Which of them say what a script made, and what that is.
    made: Vec<(Range<usize>, ScriptKind)>,
    /// Which of them say that an AI had a part in it.
    ai: Vec<Range<usize>>,
}

/// What is after the name of something an AI had a part in: Carbon's AI label, as far as a text can
/// have one.
fn by_ai() -> &'static str {
    tr!("common-ai")
}

impl Name {
    pub fn plain(text: impl Into<String>) -> Name {
        Name { text: text.into(), ..Name::default() }
    }

    pub fn alias(text: impl Into<String>) -> Name {
        let text = text.into();
        let all = 0..text.len();
        let aliases = if text.is_empty() { Vec::new() } else { vec![all] };
        Name { aliases, text, ..Name::default() }
    }

    /// The same as what a script made: all of it.
    #[must_use]
    pub fn made(self, kind: ScriptKind) -> Name {
        Name { made: vec![(0..self.text.len(), kind)], ..self }
    }

    /// What of it says what a script made.
    pub fn of_scripts(&self) -> impl Iterator<Item = (&str, ScriptKind)> {
        self.made.iter().map(|(range, kind)| (&self.text[range.clone()], *kind))
    }

    /// A text of the app's with names in it, each where the language has its place: `{$it}` for the
    /// one that is called `it` here.
    pub fn filled(id: &str, names: &[(&str, &Name)]) -> Name {
        crate::i18n::around(id, names.iter().map(|(place, _)| *place)).into_iter().fold(
            Name::default(),
            |name, piece| match piece {
                Piece::Text(text) => name.with(&text),
                Piece::Place(i) => name.and(names[i].1),
            },
        )
    }

    /// The same with one place in it, `{$it}`.
    pub fn around(id: &str, name: &Name) -> Name {
        Name::filled(id, &[("it", name)])
    }

    /// This, of `name`: a KPI of a series.
    pub fn of(&self, name: &Name) -> Name {
        Name::filled("kpi-value-of", &[("kpi", self), ("it", name)])
    }

    /// The same, and that an AI had a part in it.
    #[must_use]
    pub fn by_ai(mut self) -> Name {
        self.text.push(' ');
        let at = self.text.len();
        self.text.push_str(by_ai());
        self.ai.push(at..self.text.len());
        self
    }

    /// The same without that, where a label says it that is drawn beside it.
    #[must_use]
    pub fn without_ai(mut self) -> Name {
        while let Some(ai) = self.ai.pop() {
            let gap = ai.start - 1..ai.end;
            self.text.replace_range(gap.clone(), "");
            let left = |at: usize| if at >= gap.end { at - gap.len() } else { at.min(gap.start) };
            let moved = |r: &mut Range<usize>| *r = left(r.start)..left(r.end);
            self.aliases.iter_mut().for_each(moved);
            self.made.iter_mut().for_each(|(r, _)| *r = left(r.start)..left(r.end));
        }
        self
    }

    /// Whether it says so.
    pub fn is_by_ai(&self) -> bool {
        !self.ai.is_empty()
    }

    /// A name after its alias, if it has one.
    pub fn after(alias: Option<&str>, name: &str) -> Name {
        match alias {
            Some(alias) => Name::alias(alias).with(APART).with(name),
            None => Name::plain(name),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Where a search finds a series that is called `name`, in what [`Name::after`] makes of it
    /// and its alias. `aliases`, whether it looks at that at all, and then its words may be in
    /// either of the two; without, only the name decides.
    pub fn find(
        pattern: &Pattern,
        alias: Option<&str>,
        name: &str,
        aliases: bool,
    ) -> Option<Vec<Range<usize>>> {
        match alias {
            None => pattern.find(name),
            Some(_) if aliases => pattern.find(Name::after(alias, name).text()),
            Some(alias) => {
                let before = alias.len() + APART.len();
                let found = pattern.find(name)?.into_iter();
                Some(found.map(|r| r.start + before..r.end + before).collect())
            }
        }
    }

    /// Whether it finds it, which is quicker than to say where.
    pub fn found(pattern: &Pattern, alias: Option<&str>, name: &str, aliases: bool) -> bool {
        match alias.filter(|_| aliases) {
            Some(alias) => pattern.matches(Name::after(Some(alias), name).text()),
            None => pattern.matches(name),
        }
    }

    /// Where what is after the alias begins, which it does with.
    pub fn after_the_alias(&self) -> usize {
        self.aliases.first().map_or(0, |a| (a.end + APART.len()).min(self.text.len()))
    }

    pub fn has_alias(&self) -> bool {
        !self.aliases.is_empty()
    }

    /// With some text after it that is no alias.
    #[must_use]
    pub fn with(mut self, text: &str) -> Name {
        self.text.push_str(text);
        self
    }

    /// With another after it.
    #[must_use]
    pub fn and(mut self, next: &Name) -> Name {
        let at = self.text.len();
        self.text.push_str(&next.text);
        self.aliases.extend(next.aliases.iter().map(|a| a.start + at..a.end + at));
        self.made.extend(next.made.iter().map(|(a, kind)| (a.start + at..a.end + at, *kind)));
        self.ai.extend(next.ai.iter().map(|a| a.start + at..a.end + at));
        self
    }

    /// Some of them one after the other, `between` them.
    pub fn joined<'a>(names: impl IntoIterator<Item = &'a Name>, between: &str) -> Name {
        names.into_iter().enumerate().fold(Name::default(), |out, (i, name)| {
            let out = if i == 0 { out } else { out.with(between) };
            out.and(name)
        })
    }

    /// Some of them in a line: the first `most`, and how many there are besides.
    pub fn list(names: &[Name], most: usize) -> Name {
        let shown = Name::joined(&names[..names.len().min(most)], ", ");
        match names.len().saturating_sub(most) {
            0 => shown,
            more => shown.with(&format!(" +{more}")),
        }
    }

    /// Set in `font`, and in its italics what is an alias.
    pub fn job(&self, font: &FontId, ink: Color32) -> LayoutJob {
        self.marked(&[], TextFormat::simple(font.clone(), ink), |_| {})
    }

    /// The same on `ground`, and what a script made in the colour of that, as far as it can be read
    /// there.
    pub fn job_on(&self, font: &FontId, ink: Color32, ground: Color32) -> LayoutJob {
        self.set(&[], TextFormat::simple(font.clone(), ink), Some(ground), |_| {})
    }

    /// Set as `format` says, the ranges `marks` of it as `mark` changes that.
    pub fn marked(
        &self,
        marks: &[Range<usize>],
        format: TextFormat,
        mark: impl Fn(&mut TextFormat),
    ) -> LayoutJob {
        self.set(marks, format, None, mark)
    }

    /// The same on `ground`, as [`Name::job_on`] has it.
    pub fn marked_on(
        &self,
        marks: &[Range<usize>],
        format: TextFormat,
        ground: Color32,
        mark: impl Fn(&mut TextFormat),
    ) -> LayoutJob {
        self.set(marks, format, Some(ground), mark)
    }

    fn set(
        &self,
        marks: &[Range<usize>],
        format: TextFormat,
        ground: Option<Color32>,
        mark: impl Fn(&mut TextFormat),
    ) -> LayoutJob {
        // Where one of them begins or ends.
        let made = || self.made.iter().filter(|_| ground.is_some());
        let mut cuts: Vec<usize> = [0, self.text.len()].into();
        let all = self.aliases.iter().chain(marks).chain(made().map(|(r, _)| r)).chain(&self.ai);
        cuts.extend(all.flat_map(|r| [r.start, r.end]));
        cuts.sort_unstable();
        cuts.dedup();
        let within = |ranges: &[Range<usize>], at: usize| ranges.iter().any(|r| r.contains(&at));
        let mut job = LayoutJob::default();
        if self.text.is_empty() {
            // A line all the same, or it has no height: where one is written, the caret would hang
            // from the middle of the field.
            job.append("", 0.0, format.clone());
        }
        for part in cuts.windows(2) {
            let mut format = format.clone();
            if within(&self.aliases, part[0]) {
                format.font_id = carbon::italic(&format.font_id);
            }
            let kind = made().find(|(r, _)| r.contains(&part[0])).map(|(_, kind)| *kind);
            if let Some((kind, ground)) = kind.zip(ground) {
                format.color = kind.ink_on(ground);
            }
            if within(marks, part[0]) {
                mark(&mut format);
            }
            if within(&self.ai, part[0]) {
                // The label as it is under the pointer: a text has no outline.
                format.font_id = carbon::semibold(format.font_id.size * 0.75);
                format.valign = egui::Align::Center;
                if format.color != Color32::PLACEHOLDER {
                    format.background = format.color;
                    format.color = on_top_of(format.color);
                }
            }
            job.append(&self.text[part[0]..part[1]], 0.0, format);
        }
        job
    }

    /// How wide it is in a line of `font`.
    pub fn width(&self, ctx: &Context, font: &FontId) -> f32 {
        ctx.fonts_mut(|f| f.layout_job(self.job(font, Color32::WHITE)).size().x)
    }

    /// It cut in the middle to fit `room`.
    pub fn fitted(&self, ctx: &Context, font: &FontId, room: f32) -> Name {
        self.fitted_marked(ctx, &[], font, room).0
    }

    /// It cut in the middle to fit `room`, and where the ranges `marks` of it are then. What a script
    /// made of something keeps what says so, as long as there is some room for what it was made of.
    pub fn fitted_marked(
        &self,
        ctx: &Context,
        marks: &[Range<usize>],
        font: &FontId,
        room: f32,
    ) -> (Name, Vec<Range<usize>>) {
        let cut = |gap: &Range<usize>| Name {
            text: text::without(&self.text, gap),
            aliases: text::moved(&self.aliases, gap),
            made: self
                .made
                .iter()
                .flat_map(|(r, kind)| {
                    text::moved(std::slice::from_ref(r), gap).into_iter().map(|r| (r, *kind))
                })
                .collect(),
            ai: text::moved(&self.ai, gap),
        };
        let wide = |gap: Option<&Range<usize>>| match gap {
            Some(gap) => cut(gap).width(ctx, font),
            None => self.width(ctx, font),
        };
        const SOME: usize = 5;
        let source = self.made.last().map_or("", |(made, _)| &self.text[..made.start]);
        let source = source.strip_suffix(WITHIN).unwrap_or(source);
        let of_source = text::gap_to_fit(source, room, wide).filter(|gap| {
            let left = source[..gap.start].chars().count() + source[gap.end..].chars().count();
            left >= SOME && wide(Some(gap)) <= room
        });
        let gap = of_source.or_else(|| text::gap_to_fit(&self.text, room, wide));
        match gap {
            Some(gap) => (cut(&gap), text::moved(marks, &gap)),
            None => (self.clone(), marks.to_vec()),
        }
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl From<&str> for Name {
    fn from(text: &str) -> Name {
        Name::plain(text)
    }
}

impl From<&String> for Name {
    fn from(text: &String) -> Name {
        Name::plain(text)
    }
}

impl From<String> for Name {
    fn from(text: String) -> Name {
        Name::plain(text)
    }
}

/// By its text, whatever of it is an alias.
impl PartialEq<&str> for Name {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

// --- aliases ------------------------------------------------------------------------------------

/// What can be given an alias: a file, and a series of one or made by a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Named {
    File(FileId),
    Series(SeriesKey),
}

impl Named {
    pub fn file(self) -> FileId {
        match self {
            Named::File(id) => id,
            Named::Series(key) => key.file,
        }
    }
}

/// The aliases there are.
#[derive(Clone, Debug, Default)]
pub struct Aliases {
    /// As they were typed, with a space at the end while another word is to follow.
    given: HashMap<Named, String>,
    changes: u64,
}

impl Aliases {
    /// That of something, if it has one: there is more to it than spaces.
    pub fn of(&self, what: Named) -> Option<&str> {
        if self.given.is_empty() {
            return None;
        }
        self.given.get(&what).map(|a| a.trim()).filter(|a| !a.is_empty())
    }

    /// That of something as it was typed.
    pub fn typed(&self, what: Named) -> &str {
        self.given.get(&what).map_or("", String::as_str)
    }

    /// Give something an alias, or take it away with an empty one.
    pub fn set(&mut self, what: Named, alias: String) {
        if alias.is_empty() {
            self.given.remove(&what);
        } else {
            self.given.insert(what, alias);
        }
        self.changes += 1;
    }

    /// Take over those that a file itself has for its series.
    pub fn of_file(&mut self, file: FileId, series: &[SeriesInfo]) {
        let own = series.iter().filter_map(|s| Some((s.id, s.alias.clone()?)));
        let own = own.map(|(series, a)| (Named::Series(SeriesKey { file, series }), a));
        self.given.extend(own);
        self.changes += 1;
    }

    /// Have them as they were in `was`.
    pub(crate) fn restore(&mut self, was: &Aliases) {
        self.given.clone_from(&was.given);
        self.changes += 1;
    }

    /// Whether these are the same ones, however they came to be.
    pub(crate) fn same(&self, other: &Aliases) -> bool {
        self.given == other.given
    }

    pub fn retain(&mut self, stays: impl Fn(Named) -> bool) {
        self.given.retain(|&what, _| stays(what));
        self.changes += 1;
    }

    /// Another number than before whenever one changed.
    pub fn changes(&self) -> u64 {
        self.changes
    }
}

// --- legends ------------------------------------------------------------------------------------

/// What a legend says of the file a series is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FilePart {
    #[default]
    None,
    Name,
    /// Its alias, or its name if it has none.
    Alias,
}

impl FilePart {
    pub const ALL: [FilePart; 3] = [FilePart::None, FilePart::Name, FilePart::Alias];

    pub fn label(self) -> &'static str {
        match self {
            FilePart::None => tr!("options-legend-file-none"),
            FilePart::Name => tr!("options-legend-file-name"),
            FilePart::Alias => tr!("options-legend-file-alias"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            FilePart::None => tr!("options-legend-file-none.hint"),
            FilePart::Name => tr!("options-legend-file-name.hint"),
            FilePart::Alias => tr!("options-legend-file-alias.hint"),
        }
    }
}

/// What a legend says of the series itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SeriesPart {
    Name,
    /// Its alias, or its name if it has none.
    #[default]
    Alias,
}

impl SeriesPart {
    pub const ALL: [SeriesPart; 2] = [SeriesPart::Name, SeriesPart::Alias];

    pub fn label(self) -> &'static str {
        match self {
            SeriesPart::Name => tr!("options-legend-series-name"),
            SeriesPart::Alias => tr!("options-legend-series-alias"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            SeriesPart::Name => tr!("options-legend-series-name.hint"),
            SeriesPart::Alias => tr!("options-legend-series-alias.hint"),
        }
    }
}

/// How the entries of a legend are written, over a plot and in a picture of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Legend {
    pub file: FilePart,
    pub series: SeriesPart,
}

/// What a legend can say of a series, whatever it is asked to: in turn by name, and by alias
/// where there is one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {
    file: [Name; 2],
    /// The groups that tell it from another of its name.
    groups: Option<String>,
    series: [Name; 2],
    unit: String,
}

impl Parts {
    pub fn said(&self, how: Legend) -> Name {
        let out = match how.file {
            FilePart::None => Name::default(),
            FilePart::Name => self.file[0].clone().with(WITHIN),
            FilePart::Alias => self.file[1].clone().with(WITHIN),
        };
        let series = &self.series[usize::from(how.series == SeriesPart::Alias)];
        // Called by its alias it is told from the others by that.
        let out = match self.groups.as_ref().filter(|_| !series.has_alias()) {
            Some(groups) => out.with(groups).with(WITHIN),
            None => out,
        };
        out.and(series).with(&units::in_brackets(&self.unit))
    }
}

// --- what there is ------------------------------------------------------------------------------

/// What stands after the name of a source: what a script of this kind made of it.
fn made_after(rest: &str, kind: ScriptKind) -> Name {
    match rest.strip_prefix(WITHIN) {
        Some(says) => Name::plain(WITHIN).and(&Name::plain(says).made(kind)),
        None => Name::plain(rest),
    }
}

impl App {
    /// A file's name, after its alias.
    pub fn file_name(&self, id: FileId) -> Name {
        self.file(id).map_or_else(Name::default, |f| self.name_of(f))
    }

    pub(crate) fn name_of(&self, f: &OpenFile) -> Name {
        Name::after(self.aliases.of(Named::File(f.id)), &f.name())
    }

    /// Whether a search by name finds a series that is called `name` in its file.
    pub fn finds(&self, pattern: &Pattern, key: SeriesKey, name: &str) -> bool {
        Name::found(
            pattern,
            self.aliases.of(Named::Series(key)),
            name,
            self.settings.search_aliases,
        )
    }

    /// A series' name, after its alias.
    pub fn series_name(&self, key: SeriesKey) -> Name {
        self.marked_if_ai(key, self.after_alias(key, self.own_name(key)))
    }

    /// A name of a series, and that an AI had a part in it if one did.
    pub fn marked_if_ai(&self, key: SeriesKey, name: Name) -> Name {
        match self.is_by_ai(key.file) {
            true => name.by_ai(),
            false => name,
        }
    }

    /// The name a series has: of what a script made, what that is after its source.
    fn own_name(&self, key: SeriesKey) -> Name {
        let name = self.info(key).map_or("", |s| s.name.as_str());
        let Some(d) = self.result(key.file) else { return Name::plain(name) };
        let source = match d.source {
            MadeOf::Series(source) => self.own_name(source),
            other => Name::plain(self.plain_name(other)),
        };
        match name.strip_prefix(source.text()) {
            Some(rest) => source.and(&made_after(rest, d.kind)),
            None => Name::plain(name),
        }
    }

    /// The alias of a series, in the colour of what a script made if it is that.
    fn alias_of(&self, key: SeriesKey) -> Option<Name> {
        let alias = Name::alias(self.aliases.of(Named::Series(key))?);
        Some(match self.result(key.file) {
            Some(d) => alias.made(d.kind),
            None => alias,
        })
    }

    fn after_alias(&self, key: SeriesKey, name: Name) -> Name {
        match self.alias_of(key) {
            Some(alias) => alias.with(APART).and(&name),
            None => name,
        }
    }

    /// What a script is run on, after its alias. A group has none.
    pub fn source_name(&self, source: MadeOf) -> Name {
        match source {
            MadeOf::Series(key) => self.series_name(key),
            MadeOf::Group(..) => Name::plain(self.plain_name(source)),
            MadeOf::File(file) => self.file_name(file),
        }
    }

    /// Where something is from that a script can be run on: its file, and the groups it is in there.
    pub fn where_from(&self, source: MadeOf) -> String {
        let root = self.root(source.file());
        let file = self.file(root).map(OpenFile::name).unwrap_or_default();
        let ds = self.dataset(source.file()).filter(|_| root == source.file());
        let groups = ds.map(|ds| {
            let within = match source {
                MadeOf::Series(key) => ds.series(key.series).and_then(|s| s.group),
                MadeOf::Group(_, group) => ds.group(group).and_then(|g| g.parent),
                MadeOf::File(_) => None,
            };
            crate::inspector::group_path(ds, within)
        });
        match source {
            MadeOf::File(_) => String::new(),
            _ => [file, groups.unwrap_or_default()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" › "),
        }
    }

    /// A series' name with its unit, after its alias and the groups that tell it from another
    /// plotted series of that name.
    pub fn label(&self, key: SeriesKey) -> Name {
        let Some(info) = self.info(key) else { return Name::default() };
        let name = match self.groups_before(key) {
            Some(groups) => Name::plain(groups).with(WITHIN).and(&self.own_name(key)),
            None => self.own_name(key),
        };
        let name = self.marked_if_ai(key, self.after_alias(key, name));
        name.with(&units::in_brackets(info.unit.label()))
    }

    /// What a plot's legend calls a series, as Options says.
    pub fn legend(&self, key: SeriesKey) -> Name {
        let unit = self.info(key).map_or("", |s| s.unit.label());
        self.parts(key, unit).said(self.settings.legend)
    }

    /// What a legend can say of a series that is drawn in `unit`.
    pub fn parts(&self, key: SeriesKey, unit: &str) -> Parts {
        let file = self.root(key.file);
        let name = Name::plain(self.file(file).map_or_else(String::new, OpenFile::name));
        let alias = self.aliases.of(Named::File(file)).map_or_else(|| name.clone(), Name::alias);
        Parts {
            file: [name, alias],
            groups: self.groups_before(key).map(str::to_owned),
            series: [self.own_name(key), self.short_name(key)]
                .map(|name| self.marked_if_ai(key, name)),
            unit: unit.to_owned(),
        }
    }

    /// A series' alias, or its name if it has none: what a script made of a series with an alias
    /// is called after that.
    fn short_name(&self, key: SeriesKey) -> Name {
        if let Some(alias) = self.alias_of(key) {
            return alias;
        }
        let name = self.info(key).map_or("", |s| s.name.as_str());
        let of_source = self.result(key.file).and_then(|d| {
            let source = d.source.series()?;
            let rest = name.strip_prefix(self.info(source)?.name.as_str())?;
            Some(self.short_name(source).and(&made_after(rest, d.kind)))
        });
        of_source.unwrap_or_else(|| self.own_name(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What of a name is in italics.
    fn slanted(name: &Name) -> Vec<&str> {
        name.aliases.iter().map(|r| &name.text[r.clone()]).collect()
    }

    #[test]
    fn an_alias_is_before_the_name_and_in_italics() {
        let name = Name::after(Some("Vorderachse"), "ch_17");
        assert_eq!(name, "Vorderachse • ch_17");
        assert_eq!(slanted(&name), ["Vorderachse"]);
        assert!(name.has_alias());
        let none = Name::after(None, "ch_17");
        assert_eq!(none, "ch_17");
        assert!(!none.has_alias());

        let job = name.job(&carbon::sans(13.0), Color32::PLACEHOLDER);
        assert_eq!(job.text, "Vorderachse • ch_17");
        let fonts: Vec<FontId> = job.sections.iter().map(|s| s.format.font_id.clone()).collect();
        let upright = carbon::sans(13.0);
        assert_eq!(fonts, [carbon::italic(&upright), upright.clone()]);
        assert_ne!(fonts[0], fonts[1]);
    }

    #[test]
    fn names_are_put_together_with_their_italics() {
        let names = [Name::after(Some("Öl"), "T_oil"), "speed".into(), Name::alias("n")];
        let list = Name::list(&names, 3);
        assert_eq!(list, "Öl • T_oil, speed, n");
        assert_eq!(slanted(&list), ["Öl", "n"]);
        assert_eq!(Name::list(&names, 1), "Öl • T_oil +2");
        assert_eq!(Name::list(&[], 3), "");
        assert_eq!(slanted(&Name::alias("")), [""; 0]);
    }

    #[test]
    fn a_search_finds_an_alias_or_only_the_name() {
        let find = |words: &str, alias: Option<&str>, aliases: bool| {
            let pattern = Pattern::new(words, false);
            let at = Name::find(&pattern, alias, "ch_17", aliases);
            assert_eq!(at.is_some(), Name::found(&pattern, alias, "ch_17", aliases), "{words}");
            let whole = Name::after(alias, "ch_17");
            at.map(|at| at.into_iter().map(|r| whole.text()[r].to_owned()).collect::<Vec<_>>())
        };
        let axle = Some("Öl vorn");
        // Its words may be in either of the two.
        assert_eq!(find("vorn", axle, true).unwrap(), ["vorn"]);
        assert_eq!(find("vorn 17", axle, true).unwrap(), ["vorn", "17"]);
        assert_eq!(find("vorn", axle, false), None);
        assert_eq!(find("vorn 17", axle, false), None);
        // The name is found either way, and marked where it is in the row, after the alias.
        assert_eq!(find("CH*7", axle, true).unwrap(), ["ch", "7"]);
        assert_eq!(find("CH*7", axle, false).unwrap(), ["ch", "7"]);
        assert_eq!(find("17", None, false).unwrap(), ["17"]);
        assert_eq!(find("", axle, false).unwrap(), [""; 0]);
    }

    #[test]
    fn what_is_marked_in_a_name_is_so_over_its_italics() {
        // "ab • cd", found by "b*c": across both parts.
        let name = Name::after(Some("ab"), "cd");
        let (b, c) = (1..2, "ab • ".len().."ab • c".len());
        let format = TextFormat::simple(carbon::sans(13.0), Color32::WHITE);
        let job = name.marked(&[b, c], format, |f| f.background = Color32::RED);
        let parts: Vec<(&str, bool, bool)> = job
            .sections
            .iter()
            .map(|s| {
                let range = s.byte_range.start.0..s.byte_range.end.0;
                let italic = s.format.font_id != carbon::sans(13.0);
                (&job.text[range], italic, s.format.background == Color32::RED)
            })
            .collect();
        let want = [
            ("a", true, false),
            ("b", true, true),
            (" • ", false, false),
            ("c", false, true),
            ("d", false, false),
        ];
        assert_eq!(parts, want);
    }

    #[test]
    fn what_a_script_made_is_in_its_colour_wherever_it_can_be_read() {
        let kind = ScriptKind::Analysis;
        let name = Name::after(Some("axle"), "speed").and(&made_after(" › Spectrogram", kind));
        assert_eq!(name, "axle • speed › Spectrogram");
        assert_eq!(name.of_scripts().collect::<Vec<_>>(), [("Spectrogram", kind)]);
        let ground = Color32::from_gray(0xe0);
        let job = name.job_on(&carbon::sans(13.0), Color32::BLACK, ground);
        let last = job.sections.last().unwrap();
        assert_eq!(&job.text[last.byte_range.start.0..], "Spectrogram");
        assert_eq!(last.format.color, kind.ink_on(ground));
        assert!(job.sections[..2].iter().all(|s| s.format.color == Color32::BLACK));
        // Where it is only cut, and not on a ground, it is as the rest of it.
        let plain = name.job(&carbon::sans(13.0), Color32::BLACK);
        assert!(plain.sections.iter().all(|s| s.format.color == Color32::BLACK));

        for t in [carbon::tokens(false), carbon::tokens(true)] {
            let grounds = [
                t.background,
                t.background_inverse,
                t.layer_01,
                t.layer_02,
                t.layer_hover_01,
                t.layer_selected_inverse,
                t.tag_gray.background,
            ];
            for kind in ScriptKind::ALL {
                for ground in grounds {
                    let contrast = crate::colourmap::contrast(kind.ink_on(ground), ground);
                    assert!(contrast >= 4.5, "{kind:?} on {ground:?}: {contrast}");
                }
                // Under the pointer it is a little less.
                let hover = t.tag_gray.hover;
                assert!(crate::colourmap::contrast(kind.ink_on(hover), hover) >= 4.0);
            }
        }
    }

    #[test]
    fn a_name_that_is_cut_keeps_its_italics() {
        let ctx = Context::default();
        carbon::install(&ctx);
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |_| {}).drop_without_applying_deltas();
        }
        let font = carbon::sans(13.0);
        let name = Name::after(Some("The front axle's left wheel"), "wheel_speed_front_left");
        let whole = name.width(&ctx, &font);
        assert_eq!(name.fitted(&ctx, &font, whole + 1.0), name);
        let room = whole / 2.0;
        let cut = name.fitted(&ctx, &font, room);
        assert!(cut.width(&ctx, &font) <= room && cut.text().contains('…'), "{cut}");
        let alias = slanted(&cut);
        assert!(alias.len() == 1 && alias[0].starts_with("The front"), "{alias:?}");
        assert!(cut.text().ends_with("_left") && !alias[0].contains("left"), "{cut}");
    }

    #[test]
    fn a_name_that_is_cut_keeps_what_made_it() {
        let ctx = Context::default();
        carbon::install(&ctx);
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |_| {}).drop_without_applying_deltas();
        }
        let font = carbon::sans(13.0);
        let name =
            Name::plain("Acceleration Front").and(&made_after(" › Count", ScriptKind::Analysis));
        let whole = name.width(&ctx, &font);
        assert_eq!(name.fitted(&ctx, &font, whole + 1.0), name);
        let cut = name.fitted(&ctx, &font, whole * 0.75);
        assert!(cut.width(&ctx, &font) <= whole * 0.75);
        assert!(cut.text().starts_with("Ac") && cut.text().ends_with(" › Count"), "{cut}");
        assert_eq!(cut.of_scripts().collect::<Vec<_>>(), [("Count", ScriptKind::Analysis)]);
        // Where next to nothing would be left of the rest, it is cut as any other.
        let cut = name.fitted(&ctx, &font, whole * 0.4);
        assert!(
            cut.width(&ctx, &font) <= whole * 0.4 && !cut.text().ends_with(" › Count"),
            "{cut}"
        );
    }

    #[test]
    fn an_alias_is_what_was_typed_without_the_spaces_around_it() {
        let mut aliases = Aliases::default();
        let file = Named::File(1);
        let before = aliases.changes();
        aliases.set(file, "Run ".to_owned());
        assert_eq!((aliases.of(file), aliases.typed(file)), (Some("Run"), "Run "));
        assert_ne!(aliases.changes(), before);
        aliases.set(file, "  ".to_owned());
        assert_eq!((aliases.of(file), aliases.typed(file)), (None, "  "));
        aliases.set(file, String::new());
        assert_eq!(aliases.typed(file), "");
        assert!(aliases.given.is_empty());
    }

    #[test]
    fn a_legend_says_what_it_is_asked_to() {
        let parts = Parts {
            file: [Name::plain("a.mf4"), Name::alias("Winter")],
            groups: Some("run_1".to_owned()),
            series: [Name::plain("v"), Name::alias("Speed")],
            unit: "km/h".to_owned(),
        };
        let said = |file, series| parts.said(Legend { file, series });
        assert_eq!(said(FilePart::None, SeriesPart::Name), "run_1 › v [km/h]");
        assert_eq!(said(FilePart::None, SeriesPart::Alias), "Speed [km/h]");
        assert_eq!(said(FilePart::Name, SeriesPart::Name), "a.mf4 › run_1 › v [km/h]");
        let both = said(FilePart::Alias, SeriesPart::Alias);
        assert_eq!(both, "Winter › Speed [km/h]");
        assert_eq!(slanted(&both), ["Winter", "Speed"]);

        // Without aliases, the names; without a unit, none.
        let bare = Parts {
            file: ["a.mf4".into(), "a.mf4".into()],
            series: ["v".into(), "v".into()],
            ..Parts::default()
        };
        let all = Legend { file: FilePart::Alias, series: SeriesPart::Alias };
        assert_eq!(bare.said(all), "a.mf4 › v");
        assert!(!bare.said(all).has_alias());
        assert_eq!(bare.said(Legend::default()), "v");
    }
}
