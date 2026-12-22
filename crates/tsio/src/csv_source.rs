//! CSV and TSV files, as a [`Table`] of columns ([`crate::table`]). There is no one way to write
//! them, so how one is written is seen from how it begins ([`look`]): what is between the cells,
//! whether numbers have a decimal comma, which line has the names of the columns -- a column
//! without one is called `Column 1` and so on -- and whether there are units below them.
//!
//! Opening goes over all of the file once, in parallel, and keeps where its rows are and what is
//! in each column: whole numbers, numbers, dates, times of the day, truths, or text. The cells of
//! a column are read when they are asked for, out of the mapped file.

mod cell;
mod look;
mod rows;

use std::ops::{Deref, Range};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use arrow_array::builder::StringBuilder;
use arrow_array::{
    Array, ArrayRef, BooleanArray, Float64Array, Int64Array, NullArray, Time64NanosecondArray,
    TimestampNanosecondArray,
};
use arrow_buffer::NullBuffer;
use arrow_schema::{DataType, Field, Fields, TimeUnit};
use memmap2::Mmap;
use regex::Regex;
use tsmodel::timeguess::{self, Monotonic};
use tsmodel::{Confidence, Dataset, Error, MetaValue, Origin, Result, Source};

pub use crate::table::Layout;
use crate::table::{aerr, series_of, Clue, Table};
use crate::Progress;
use look::Look;
use rows::Splitter;

/// What these files are called, whatever is in them.
const EXTENSIONS: [&str; 3] = ["csv", "tsv", "tab"];
/// So much of a file shows how it is written.
const BEGINNING: usize = 256 << 10;
/// The rows of so many bytes are gone through at once.
const BLOCK: usize = 1 << 20;
/// Of the cells of a column so many of a hundred can be something else than it: they are without a
/// value then. With more of them it is a column of text.
const ODD_MOST: usize = 10;

/// The bytes of a file as they are, or made UTF-8 of UTF-16.
enum Text {
    Mapped(Mmap),
    Made(Vec<u8>),
}

impl Deref for Text {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Text::Mapped(map) => map,
            Text::Made(bytes) => bytes,
        }
    }
}

/// Before the text of a file in UTF-8, where a program puts it there.
const MARK: &[u8] = b"\xEF\xBB\xBF";

/// UTF-16, which has a mark as its first letter, as UTF-8.
fn from_utf16(bytes: &[u8]) -> Option<Vec<u8>> {
    let of: fn([u8; 2]) -> u16 = match bytes {
        [0xFF, 0xFE, ..] => u16::from_le_bytes,
        [0xFE, 0xFF, ..] => u16::from_be_bytes,
        _ => return None,
    };
    let units = bytes[2..].chunks_exact(2).map(|b| of([b[0], b[1]]));
    let mut out = String::with_capacity(bytes.len() / 2);
    out.extend(char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
    Some(out.into_bytes())
}

fn has_extension(path: &Path) -> bool {
    let extension = path.extension().and_then(|e| e.to_str());
    extension.is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Whether a file is a table in text, going by how it begins and by what it is called.
pub fn is_one(path: &Path, beginning: &[u8]) -> bool {
    let whole = beginning.len() < BEGINNING;
    let made = from_utf16(beginning);
    let text = made.as_deref().unwrap_or(beginning);
    look::look(text.strip_prefix(MARK).unwrap_or(text), whole, has_extension(path)).is_some()
}

/// How much of a file [`is_one`] is to be given.
pub const LOOKED_AT: usize = BEGINNING;

/// `names` is what its time may be called besides what is known.
pub fn open(
    path: &Path,
    layout: &Layout,
    names: Option<&Regex>,
    progress: &Progress,
) -> Result<(Dataset, Arc<dyn Source>)> {
    let file = std::fs::File::open(path)?;
    // SAFETY: as for the other formats: the map is only read, and a file that another program
    // shortens meanwhile is not something this one can guard against.
    let map = unsafe { Mmap::map(&file)? };
    let text = from_utf16(&map).map_or(Text::Mapped(map), Text::Made);
    open_text(text, Origin::from_path(path, "CSV"), has_extension(path), layout, names, progress)
}

/// Open a table that is held in memory (tests).
pub fn open_bytes(bytes: &[u8], name: &str, layout: &Layout) -> Result<(Dataset, Arc<dyn Source>)> {
    let mut origin = Origin::from_path(name, "CSV");
    origin.size = bytes.len() as u64;
    let text = Text::Made(from_utf16(bytes).unwrap_or_else(|| bytes.to_vec()));
    open_text(text, origin, true, layout, None, &Progress::default())
}

fn open_text(
    text: Text,
    mut origin: Origin,
    sure: bool,
    layout: &Layout,
    names: Option<&Regex>,
    progress: &Progress,
) -> Result<(Dataset, Arc<dyn Source>)> {
    let mark = if text.starts_with(MARK) { MARK.len() } else { 0 };
    let begins = &text[mark..text.len().min(mark + BEGINNING)];
    let whole = mark + begins.len() == text.len();
    let mut look = look::look(begins, whole, sure)
        .ok_or_else(|| Error::format("there is no table in this text"))?;
    look.begin += mark;

    let encoding = match &text {
        Text::Made(_) if origin.size != text.len() as u64 => "UTF-16",
        _ if std::str::from_utf8(begins).is_ok_and(|s| s.is_ascii()) => "ASCII",
        // Cut in the middle of a letter, the beginning is still in UTF-8.
        _ if std::str::from_utf8(begins).map_or_else(|e| e.error_len().is_none(), |_| true) => {
            "UTF-8"
        }
        _ => "Windows-1252",
    };
    let between = match look.splitter.delimiter {
        b'\t' => "tab",
        b';' => "semicolon",
        b',' => "comma",
        b'|' => "vertical bar",
        _ => "another",
    };
    if look.splitter.delimiter == b'\t' {
        origin.format = "TSV".to_owned();
    }
    let mut ds = Dataset::new(origin);
    for (name, value) in std::mem::take(&mut look.before) {
        // One line can be called as another is.
        let mut key = name.clone();
        let mut n = 2;
        while ds.metadata.contains_key(&key) {
            key = format!("{name} ({n})");
            n += 1;
        }
        ds.metadata.insert(key, MetaValue::Text(value));
    }
    let table = CsvTable::new(text, look, progress)?;
    let mut say = |name: &str, value: MetaValue| ds.metadata.insert(name.into(), value);
    say("separator", MetaValue::Text(between.into()));
    let mark = if table.look.comma { "comma" } else { "point" };
    say("decimal mark", MetaValue::Text(mark.into()));
    say("encoding", MetaValue::Text(encoding.into()));
    say("rows", MetaValue::UInt(table.rows as u64));
    if let Some(line) = table.look.named_in {
        say("names in line", MetaValue::UInt(line as u64));
    }
    series_of(ds, table, layout, names)
}

/// What is in the cells of a column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Nothing,
    Whole,
    Number,
    Truth,
    /// A date with a time.
    Stamp,
    /// A date alone.
    Day,
    Clock,
    Text,
}

#[derive(Clone, Copy, Debug, Default)]
struct Column {
    kind: Kind,
    /// Of a date that can be read in two ways the month is first.
    month_first: bool,
    /// So many cells have no value, those among them that are something else.
    missing: usize,
    odd: usize,
}

/// What the cells of a column were found to be.
#[derive(Clone, Copy, Debug, Default)]
struct Tally {
    missing: usize,
    whole: usize,
    number: usize,
    truth: usize,
    /// With the day first, and with the month first.
    dates: [usize; 2],
    /// Those of them that have a time too.
    timed: usize,
    clock: usize,
    text: usize,
}

impl Tally {
    /// Count a cell. `as_text`, where it is known to be one of a column of texts already.
    fn add(&mut self, bare: &[u8], comma: bool, as_text: bool) {
        if as_text {
            // What stands for no value elsewhere is a word here.
            *(if bare.is_empty() { &mut self.missing } else { &mut self.text }) += 1;
        } else if cell::whole(bare).is_some() {
            self.whole += 1;
        } else if cell::is_missing(bare) {
            self.missing += 1;
        } else if cell::number(bare, comma).is_some() {
            self.number += 1;
        } else if cell::truth(bare).is_some() {
            self.truth += 1;
        } else if cell::clock(bare).is_some() {
            self.clock += 1;
        } else {
            let read = [false, true].map(|month_first| cell::stamp(bare, month_first));
            match read[0].or(read[1]) {
                Some(stamp) => {
                    self.timed += usize::from(stamp.has_clock);
                    for (n, read) in self.dates.iter_mut().zip(read) {
                        *n += usize::from(read.is_some());
                    }
                }
                None => self.text += 1,
            }
        }
    }

    fn and(self, o: &Tally) -> Tally {
        Tally {
            missing: self.missing + o.missing,
            whole: self.whole + o.whole,
            number: self.number + o.number,
            truth: self.truth + o.truth,
            dates: [self.dates[0] + o.dates[0], self.dates[1] + o.dates[1]],
            timed: self.timed + o.timed,
            clock: self.clock + o.clock,
            text: self.text + o.text,
        }
    }

    /// The kind that nearly all of the cells are of.
    fn column(&self) -> Column {
        // As many have the month first as have the day first: with slashes between them that is
        // what is usual where it is written so.
        let month_first = self.dates[1] >= self.dates[0];
        let dates = self.dates[0].max(self.dates[1]);
        let kinds = [
            (Kind::Number, self.whole + self.number),
            (Kind::Stamp, dates),
            (Kind::Clock, self.clock),
            (Kind::Truth, self.truth),
        ];
        let all = self.whole + self.number + self.truth + self.clock + self.text;
        let all = all + self.dates[0].max(self.dates[1]);
        let (kind, n) = kinds.into_iter().max_by_key(|(_, n)| *n).expect("four of them");
        let odd = all - n;
        if all == 0 {
            return Column { missing: self.missing, ..Column::default() };
        }
        if n == 0 || odd * 100 > ODD_MOST * all {
            // An empty one is a text as well.
            return Column { kind: Kind::Text, ..Column::default() };
        }
        let kind = match kind {
            Kind::Number if self.number == 0 => Kind::Whole,
            Kind::Stamp if self.timed == 0 => Kind::Day,
            kind => kind,
        };
        Column { kind, month_first, missing: self.missing + odd, odd }
    }
}

/// Where some rows begin in the text, and how many there are before them.
#[derive(Clone, Copy, Debug)]
struct Block {
    at: usize,
    row: usize,
}

struct CsvTable {
    text: Text,
    look: Look,
    columns: Vec<Column>,
    fields: Fields,
    /// In order, and last one after all of them.
    blocks: Vec<Block>,
    rows: usize,
    /// A date and a time of the day that are in two columns: they make another one, the last.
    joined: Option<[usize; 2]>,
    /// The first column increases, and none of them has a name.
    counts: bool,
}

/// The cells of the next row of the table, and where the one after it begins; None after the
/// last. Lines that are no rows -- empty, a remark, or a text between them -- are gone past.
fn next_row(
    text: &[u8],
    look: &Look,
    mut at: usize,
    end: usize,
    last: usize,
    cells: &mut Vec<Range<usize>>,
) -> Option<usize> {
    let many = look.names.len() > 1;
    while at < end {
        // Of a row with one cell it is to be seen that it has no other.
        at = look.splitter.row(text, at, last.max(1), cells).next;
        let first = &text[cells[0].clone()];
        let lone = cells.len() == 1;
        if lone && (many || first.trim_ascii().is_empty()) {
            continue;
        }
        if look.remark.is_some_and(|r| first.trim_ascii_start().first() == Some(&r)) {
            continue;
        }
        return Some(at);
    }
    None
}

/// The parts of a text to go through at once, each beginning with a row: where each begins, and
/// last where the text ends. None if there is a cell in quotes that goes on in another line, and
/// `splitter` does not have it so.
fn parts(text: &[u8], splitter: Splitter, begin: usize) -> Vec<usize> {
    let mut out = vec![begin];
    if splitter.multiline {
        // Which line begins a row is known only from all that is before it.
        let (mut at, mut cells) = (begin, Vec::new());
        while at < text.len() {
            at = splitter.row(text, at, 0, &mut cells).next;
            if at - out[out.len() - 1] >= BLOCK && at < text.len() {
                out.push(at);
            }
        }
    } else {
        let mut at = begin + BLOCK;
        while at < text.len() {
            let Some(n) = text[at..].iter().position(|&b| b == splitter.newline) else { break };
            at += n + 1;
            if at < text.len() {
                out.push(at);
            }
            at += BLOCK;
        }
    }
    out.push(text.len());
    out
}

/// What was found in a part of the text.
struct Counted {
    rows: usize,
    tallies: Vec<Tally>,
    /// A cell in quotes goes on in the next line.
    open: bool,
}

impl CsvTable {
    fn new(text: Text, mut look: Look, progress: &Progress) -> Result<CsvTable> {
        let texts = texts(&text, &look);
        let mut found = count(&text, &look, &texts, progress)?;
        // Further down than it was looked at a cell has several lines: with the quotes of a text
        // that has no others that would be all the rest of it, so it is seen if there are more
        // rows that way.
        if !look.splitter.multiline && found.1.iter().any(|c| c.open) {
            let splitter = Splitter { multiline: true, ..look.splitter };
            let other = Look { splitter, ..look.clone() };
            let again = count(&text, &other, &texts, progress)?;
            let whole = |of: &[Counted]| of.iter().map(|c| c.rows).sum::<usize>();
            if !again.1.iter().any(|c| c.open) && whole(&again.1) > 0 {
                (look, found) = (other, again);
            }
        }
        let (at, counted) = found;
        let mut blocks = Vec::with_capacity(at.len());
        let mut rows = 0;
        for (i, &at) in at.iter().enumerate() {
            blocks.push(Block { at, row: rows });
            rows += counted.get(i).map_or(0, |c| c.rows);
        }
        let width = look.names.len();
        let mut columns: Vec<Column> = (0..width)
            .map(|i| counted.iter().fold(Tally::default(), |t, c| t.and(&c.tallies[i])).column())
            .collect();
        // What a delimiter at the end of each line makes is no column.
        while columns.len() > 1
            && columns.last().is_some_and(|c| c.kind == Kind::Nothing)
            && look.names.last().is_some_and(Option::is_none)
        {
            columns.pop();
            look.names.pop();
            look.units.pop();
        }

        let find = |kind: Kind| columns.iter().position(|c| c.kind == kind);
        let joined = match (find(Kind::Stamp), find(Kind::Day), find(Kind::Clock)) {
            (None, Some(day), Some(clock)) => Some([day, clock]),
            _ => None,
        };
        let name = |i: usize| look.names[i].clone().unwrap_or(format!("Column {}", i + 1));
        let mut fields: Vec<Field> = (0..columns.len())
            .map(|i| {
                let c = &columns[i];
                let field = Field::new(name(i), c.kind.data_type(), c.missing > 0);
                match &look.units[i] {
                    Some(unit) => field.with_metadata([("unit".to_owned(), unit.clone())]),
                    None => field,
                }
            })
            .collect();
        if let Some([day, clock]) = joined {
            let missing = columns[day].missing + columns[clock].missing > 0;
            let of = format!("{} {}", name(day), name(clock));
            fields.push(Field::new(of, Kind::Stamp.data_type(), missing));
        }
        let unnamed = look.names.iter().all(Option::is_none);
        let fields = Fields::from(fields);
        let mut table =
            CsvTable { text, look, columns, fields, blocks, rows, joined, counts: false };
        if unnamed && width > 1 && rows > 1 {
            table.counts = table.increases(0)?;
        }
        Ok(table)
    }

    /// Whether each of the numbers in a column is more than the one before it.
    fn increases(&self, column: usize) -> Result<bool> {
        if !matches!(self.columns[column].kind, Kind::Whole | Kind::Number | Kind::Clock) {
            return Ok(false);
        }
        let read = self.read(&[column], None)?;
        let read = arrow_cast::cast(&read[0], &DataType::Int64)
            .ok()
            .filter(|_| self.columns[column].kind == Kind::Clock)
            .unwrap_or_else(|| read[0].clone());
        let read = arrow_cast::cast(&read, &DataType::Float64).map_err(aerr)?;
        let values =
            arrow_array::cast::as_primitive_array::<arrow_array::types::Float64Type>(&read);
        let strict = timeguess::monotonic(values.values()) == Monotonic::Strict;
        Ok(strict && values.null_count() == 0)
    }

    /// The cells of some columns in the rows of a block that are in `rows`.
    fn read_block(&self, block: usize, rows: &Range<usize>, columns: &[usize]) -> Vec<ArrayRef> {
        let (from, end) = (self.blocks[block], self.blocks[block + 1]);
        let most = end.row.min(rows.end) - from.row.max(rows.start);
        let mut made: Vec<Made> =
            columns.iter().map(|&c| Made::new(self.columns[c], most)).collect();
        let last = columns.iter().copied().max().unwrap_or(0);
        let (mut at, mut row) = (from.at, from.row);
        let mut cells = Vec::new();
        while row < rows.end {
            let next = next_row(&self.text, &self.look, at, end.at, last, &mut cells);
            let Some(next) = next else { break };
            if row >= rows.start {
                for (made, &c) in made.iter_mut().zip(columns) {
                    let cell = cells.get(c).map_or(&[][..], |c| &self.text[c.clone()]);
                    made.push(cell, self.look.comma);
                }
            }
            (at, row) = (next, row + 1);
        }
        made.into_iter().map(Made::finish).collect()
    }
}

/// Which columns are of texts, going by some rows all over the file: they need no other look.
fn texts(text: &[u8], look: &Look) -> Vec<bool> {
    const PLACES: usize = 64;
    const ROWS: usize = 16;
    let width = look.names.len();
    let mut tallies = vec![Tally::default(); width];
    let mut cells = Vec::new();
    let room = text.len() - look.begin;
    for place in 0..PLACES {
        let mut at = look.begin + room / PLACES * place;
        if place > 0 {
            // In the middle of a line.
            let end = text[at..].iter().position(|&b| b == look.splitter.newline);
            at = end.map_or(text.len(), |n| at + n + 1);
        }
        for _ in 0..ROWS {
            let next = next_row(text, look, at, text.len(), usize::MAX, &mut cells);
            let Some(next) = next else { break };
            at = next;
            if cells.len() == width {
                for (tally, cell) in tallies.iter_mut().zip(&cells) {
                    tally.add(cell::bare(&text[cell.clone()]), look.comma, false);
                }
            }
        }
    }
    tallies.iter().map(|t| t.column().kind == Kind::Text).collect()
}

/// Go over all rows: where the parts of the text begin that were gone through at once, and what
/// is in each.
fn count(
    text: &[u8],
    look: &Look,
    texts: &[bool],
    progress: &Progress,
) -> Result<(Vec<usize>, Vec<Counted>)> {
    let at = parts(text, look.splitter, look.begin);
    let work: Vec<(Range<usize>, OnceLock<Counted>)> =
        at.windows(2).map(|w| (w[0]..w[1], OnceLock::new())).collect();
    let width = look.names.len();
    tsmodel::parallel(&work, |(part, out)| {
        if progress.is_cancelled() {
            return;
        }
        let mut counted = Counted { rows: 0, tallies: vec![Tally::default(); width], open: false };
        let (mut at, mut cells) = (part.start, Vec::new());
        while let Some(next) = next_row(text, look, at, part.end, usize::MAX, &mut cells) {
            counted.rows += 1;
            for (i, tally) in counted.tallies.iter_mut().enumerate() {
                let cell = cells.get(i).map_or(&[][..], |c| &text[c.clone()]);
                let bare = cell::bare(cell);
                tally.add(bare, look.comma, texts[i]);
                // One quote, and no other: what is in it goes on somewhere else.
                counted.open |= cell.trim_ascii_start().starts_with(b"\"")
                    && (bare.first() == Some(&b'"') || cell.trim_ascii() == b"\"");
            }
            at = next;
        }
        let _ = out.set(counted);
    });
    let counted: Option<Vec<Counted>> = work.into_iter().map(|(_, out)| out.into_inner()).collect();
    let counted = counted.ok_or_else(|| Error::format("closed while it was being opened"))?;
    Ok((at, counted))
}

impl Kind {
    fn data_type(self) -> DataType {
        match self {
            Kind::Nothing => DataType::Null,
            Kind::Whole => DataType::Int64,
            Kind::Number => DataType::Float64,
            Kind::Truth => DataType::Boolean,
            Kind::Stamp => DataType::Timestamp(TimeUnit::Nanosecond, None),
            Kind::Day => DataType::Timestamp(TimeUnit::Nanosecond, None),
            Kind::Clock => DataType::Time64(TimeUnit::Nanosecond),
            Kind::Text => DataType::Utf8,
        }
    }

    fn says(self) -> &'static str {
        match self {
            Kind::Nothing => "nothing",
            Kind::Whole => "whole numbers",
            Kind::Number => "numbers",
            Kind::Truth => "true or false",
            Kind::Stamp => "date and time",
            Kind::Day => "date",
            Kind::Clock => "time of the day",
            Kind::Text => "text",
        }
    }
}

/// The values of a column, one cell after the other.
struct Made {
    column: Column,
    /// Those that are whole numbers, and what is counted in nanoseconds.
    whole: Vec<i64>,
    number: Vec<f64>,
    truth: Vec<bool>,
    text: StringBuilder,
    /// Which have a value, once there is one that has none.
    valid: Vec<bool>,
    n: usize,
}

impl Made {
    fn new(column: Column, most: usize) -> Made {
        let room = |is: bool| if is { most } else { 0 };
        let whole = matches!(column.kind, Kind::Whole | Kind::Stamp | Kind::Day | Kind::Clock);
        Made {
            column,
            whole: Vec::with_capacity(room(whole)),
            number: Vec::with_capacity(room(column.kind == Kind::Number)),
            truth: Vec::with_capacity(room(column.kind == Kind::Truth)),
            text: StringBuilder::new(),
            valid: Vec::new(),
            n: 0,
        }
    }

    fn push(&mut self, cell: &[u8], comma: bool) {
        let bare = cell::bare(cell);
        let stamp = |month_first| cell::stamp(bare, month_first).map(|s| s.ns);
        let has = match self.column.kind {
            Kind::Nothing => true,
            Kind::Whole => keep(&mut self.whole, cell::whole(bare), 0),
            Kind::Number => {
                // Some words for no value are numbers to a computer.
                let value = cell::number(bare, comma).filter(|v| !v.is_nan());
                keep(&mut self.number, value, f64::NAN)
            }
            Kind::Truth => keep(&mut self.truth, cell::truth(bare), false),
            Kind::Stamp | Kind::Day => keep(&mut self.whole, stamp(self.column.month_first), 0),
            Kind::Clock => keep(&mut self.whole, cell::clock(bare), 0),
            Kind::Text => {
                self.text.append_value(cell::text(cell));
                true
            }
        };
        if !has && self.valid.is_empty() {
            self.valid.resize(self.n, true);
        }
        if !has || !self.valid.is_empty() {
            self.valid.push(has);
        }
        self.n += 1;
    }

    fn finish(mut self) -> ArrayRef {
        let nulls = Some(self.valid).filter(|v| !v.is_empty()).map(NullBuffer::from);
        match self.column.kind {
            Kind::Nothing => Arc::new(NullArray::new(self.n)),
            Kind::Whole => Arc::new(Int64Array::new(self.whole.into(), nulls)),
            Kind::Number => Arc::new(Float64Array::new(self.number.into(), nulls)),
            Kind::Truth => Arc::new(BooleanArray::new(self.truth.into(), nulls)),
            Kind::Stamp | Kind::Day => {
                Arc::new(TimestampNanosecondArray::new(self.whole.into(), nulls))
            }
            Kind::Clock => Arc::new(Time64NanosecondArray::new(self.whole.into(), nulls)),
            Kind::Text => Arc::new(self.text.finish()),
        }
    }
}

/// Keep a value, or `none` where there is none; whether there was one.
fn keep<T>(values: &mut Vec<T>, value: Option<T>, none: T) -> bool {
    let has = value.is_some();
    values.push(value.unwrap_or(none));
    has
}

/// A date and a time of the day, as one.
fn join(day: &ArrayRef, clock: &ArrayRef) -> Result<ArrayRef> {
    let days = arrow_cast::cast(day, &DataType::Int64).map_err(aerr)?;
    let clocks = arrow_cast::cast(clock, &DataType::Int64).map_err(aerr)?;
    let [days, clocks] = [&days, &clocks]
        .map(|a| arrow_array::cast::as_primitive_array::<arrow_array::types::Int64Type>(a));
    let sum = days.values().iter().zip(clocks.values()).map(|(d, c)| d.wrapping_add(*c));
    let nulls = NullBuffer::union(days.nulls(), clocks.nulls());
    Ok(Arc::new(TimestampNanosecondArray::new(sum.collect::<Vec<i64>>().into(), nulls)))
}

impl Table for CsvTable {
    fn fields(&self) -> &Fields {
        &self.fields
    }

    fn rows(&self) -> usize {
        self.rows
    }

    fn read(&self, roots: &[usize], rows: Option<Range<usize>>) -> Result<Vec<ArrayRef>> {
        let rows = rows.unwrap_or(0..self.rows);
        if rows.start > rows.end || rows.end > self.rows {
            let range = rows.start as u64..rows.end as u64;
            return Err(Error::Range { range, len: self.rows as u64 });
        }
        // The one that is made of two is read as those.
        let is_made = |root: usize| root == self.columns.len();
        let mut columns: Vec<usize> = Vec::new();
        for &root in roots {
            match self.joined {
                Some(of) if is_made(root) => columns.extend(of),
                _ => columns.push(root),
            }
        }
        columns.sort_unstable();
        columns.dedup();
        if columns.last().is_some_and(|&c| c >= self.columns.len()) {
            return Err(Error::format("the table has no such column"));
        }
        let from = self.blocks.partition_point(|b| b.row <= rows.start).saturating_sub(1);
        let to = self.blocks.partition_point(|b| b.row < rows.end).min(self.blocks.len() - 1);
        let work: Vec<(usize, OnceLock<Vec<ArrayRef>>)> =
            (from..to).map(|block| (block, OnceLock::new())).collect();
        tsmodel::parallel(&work, |(block, out)| {
            let _ = out.set(self.read_block(*block, &rows, &columns));
        });
        let parts: Vec<Vec<ArrayRef>> =
            work.into_iter().filter_map(|(_, out)| out.into_inner()).collect();
        let whole = |c: usize| -> Result<ArrayRef> {
            let i = columns.binary_search(&c).expect("it was read");
            let all: Vec<&dyn Array> = parts.iter().map(|p| p[i].as_ref()).collect();
            match all[..] {
                [] => Ok(arrow_array::new_empty_array(&self.columns[c].kind.data_type())),
                _ => arrow_select::concat::concat(&all).map_err(aerr),
            }
        };
        let of_root = |&root: &usize| match self.joined {
            Some([day, clock]) if is_made(root) => join(&whole(day)?, &whole(clock)?),
            _ => whole(root),
        };
        roots.iter().map(of_root).collect()
    }

    fn type_of(&self, root: usize, _: &Field) -> (&'static str, String) {
        let Some(column) = self.columns.get(root) else {
            return ("holds", "the date and the time of the day, joined".to_owned());
        };
        let mut says = column.kind.says().to_owned();
        if column.odd > 0 {
            says += &format!("; {} cells hold something else and have no value", column.odd);
        }
        ("holds", says)
    }

    fn time(&self) -> Option<Clue> {
        if self.joined.is_some() {
            return Some(Clue {
                column: self.columns.len(),
                confidence: Confidence::Certain,
                why: "is the date and the time of the day",
            });
        }
        self.counts.then_some(Clue {
            column: 0,
            confidence: Confidence::Guessed,
            why: "is the first of columns that have no names",
        })
    }

    fn at_once(&self) -> bool {
        true
    }
}
