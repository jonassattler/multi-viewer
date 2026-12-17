//! What a virtual dataset is made of. The HDF5 crate says that a dataset is virtual, but not
//! of what, so this is read here: the dataset's object header says where in the file's global
//! heap its list of mappings is, and each of these takes a selection of another dataset to a
//! selection of this one.

use tsmodel::{Error, Result};

use super::err;
use super::file::{followed, Mapped, Opened};

/// A count or a block that has no end.
pub const UNLIMITED: u64 = u64::MAX;
/// A selection of more pieces than this is not made out: none that is needed has as many.
const PIECES_MAX: u64 = 1 << 24;

fn damaged() -> Error {
    Error::format("the list of what the virtual dataset is made of is damaged")
}

/// A virtual dataset's parts, and the value it has where none of them is.
#[derive(Debug)]
pub struct Virtual {
    pub mappings: Vec<Mapping>,
    /// In the dataset's own type; None for zero.
    pub fill: Option<Vec<u8>>,
}

#[derive(Debug)]
pub struct Mapping {
    pub file: Name,
    pub dataset: Name,
    /// What is taken of the other dataset …
    pub source: Selection,
    /// … and where in this one it goes, value by value.
    pub target: Selection,
}

/// The name of a file or a dataset, as the texts between its `%b`, each of which stands for
/// the number of a block.
#[derive(Clone, Debug, PartialEq)]
pub struct Name(Vec<String>);

impl Name {
    fn of(text: &str) -> Name {
        let mut parts = vec![String::new()];
        let mut rest = text;
        while let Some((before, after)) = rest.split_once('%') {
            let last = parts.last_mut().expect("never empty");
            last.push_str(before);
            if let Some(after) = after.strip_prefix('b') {
                parts.push(String::new());
                rest = after;
            } else {
                last.push('%');
                rest = after.strip_prefix('%').unwrap_or(after);
            }
        }
        parts.last_mut().expect("never empty").push_str(rest);
        Name(parts)
    }

    pub fn is_numbered(&self) -> bool {
        self.0.len() > 1
    }

    pub fn with(&self, number: u64) -> String {
        self.0.join(&number.to_string())
    }
}

// --- selections -----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Selection {
    Nothing,
    All,
    /// Boxes, each by its first and its last place.
    Boxes(Vec<(Vec<u64>, Vec<u64>)>),
    /// The same steps along each dimension, whatever the place along the others.
    Steps(Vec<Steps>),
}

/// `count` blocks of `block` values, each `stride` after the one before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steps {
    pub start: u64,
    pub stride: u64,
    pub count: u64,
    pub block: u64,
}

impl Steps {
    pub fn is_unlimited(&self) -> bool {
        self.count == UNLIMITED || self.block == UNLIMITED
    }

    /// How many places before `extent` are picked.
    pub fn picked(&self, extent: u64) -> u64 {
        let Some(after) = extent.checked_sub(self.start) else { return 0 };
        if self.block == UNLIMITED {
            return after;
        }
        let (full, rest) = (after / self.stride, after % self.stride);
        if full >= self.count {
            return self.count.saturating_mul(self.block);
        }
        full.saturating_mul(self.block).saturating_add(rest.min(self.block))
    }

    /// The extent at which `n` places are picked: the opposite of [`Steps::picked`].
    pub fn extent_of(&self, n: u64) -> Option<u64> {
        if n == 0 {
            return Some(0);
        }
        if self.block == UNLIMITED {
            return self.start.checked_add(n);
        }
        let (full, rest) = ((n - 1) / self.block, (n - 1) % self.block + 1);
        full.checked_mul(self.stride)?.checked_add(self.start)?.checked_add(rest)
    }

    /// The `n`-th block alone.
    pub fn nth(&self, n: u64) -> Option<Steps> {
        let start = n.checked_mul(self.stride)?.checked_add(self.start)?;
        Some(Steps { start, count: 1, ..*self })
    }

    /// The places as ranges, up to `extent` where they have no end.
    fn ranges(&self, extent: u64) -> Result<Vec<(u64, u64)>> {
        let end = match self.is_unlimited() {
            true => extent,
            false => {
                let last = self.nth(self.count.saturating_sub(1)).ok_or_else(damaged)?;
                last.start.checked_add(self.block).ok_or_else(damaged)?
            }
        };
        if self.count == 0 || self.block == 0 || end <= self.start {
            return Ok(Vec::new());
        }
        if self.count == 1 || self.block == self.stride {
            return Ok(vec![(self.start, end)]);
        }
        let count = (end - self.start).div_ceil(self.stride);
        if count > PIECES_MAX {
            return Err(Error::Unsupported("a virtual dataset made of too many pieces".into()));
        }
        Ok((0..count)
            .map(|i| self.start + i * self.stride)
            .map(|at| (at, at.saturating_add(self.block).min(end)))
            .collect())
    }
}

impl Selection {
    /// The dimension along which it has no end.
    pub fn unlimited(&self) -> Option<usize> {
        match self {
            Selection::Steps(steps) => steps.iter().position(Steps::is_unlimited),
            _ => None,
        }
    }

    /// The shape a dataset must have at least, along the dimensions where this has an end.
    pub fn least(&self, shape: &mut [u64]) {
        let ends: Vec<u64> = match self {
            Selection::Nothing | Selection::All => return,
            Selection::Boxes(boxes) => (0..shape.len())
                .map(|d| boxes.iter().filter_map(|(_, last)| last.get(d)).max())
                .map(|last| last.map_or(0, |l| l.saturating_add(1)))
                .collect(),
            Selection::Steps(steps) => steps
                .iter()
                .map(|s| match s.is_unlimited() || s.count == 0 {
                    true => 0,
                    false => s.extent_of(s.count.saturating_mul(s.block)).unwrap_or(0),
                })
                .collect(),
        };
        for (n, end) in shape.iter_mut().zip(ends) {
            *n = (*n).max(end);
        }
    }

    /// The places it picks of a dataset of this shape.
    pub fn places(&self, shape: &[u64]) -> Result<Spans> {
        let places = match self {
            Selection::Nothing => Spans::default(),
            Selection::All => Spans::product(shape.iter().map(|&n| vec![(0, n)]).collect())?,
            Selection::Steps(steps) => {
                if steps.len() != shape.len() {
                    return Err(damaged());
                }
                let ranges = steps.iter().zip(shape).map(|(s, &n)| s.ranges(n));
                Spans::product(ranges.collect::<Result<_>>()?)?
            }
            Selection::Boxes(boxes) => {
                if boxes.iter().any(|(first, _)| first.len() != shape.len()) {
                    return Err(damaged());
                }
                Spans::of_boxes(boxes.iter().collect(), 0)?
            }
        };
        Ok(places)
    }
}

/// The places a selection picks, in the order their values are stored in: the ranges along
/// the first dimension, and for each the places along the others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spans {
    pub list: Vec<Span>,
    /// How many places there are.
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub start: u64,
    pub end: u64,
    /// How many places the spans before this one have.
    pub before: u64,
    /// None along the last dimension.
    below: Option<std::sync::Arc<Spans>>,
}

impl Span {
    /// How many places there are to each step along this dimension.
    fn inner(&self) -> u64 {
        self.below.as_ref().map_or(1, |b| b.size)
    }

    fn size(&self) -> u64 {
        // Counted without overflow when the span was added.
        (self.end - self.start) * self.inner()
    }

    /// The pieces for steps of this span that each have places apart from each other: boxes
    /// around several steps, or a step at a time where that would be mostly what is between.
    fn rows(
        &self,
        (first, end): (u64, u64),
        gap: &dyn Fn(usize) -> u64,
        above: &mut Vec<u64>,
        out: &mut Vec<Piece>,
    ) {
        let below = self.below.as_ref().expect("along the last dimension nothing is apart");
        let (start, count) = below.hull();
        let width = count.iter().fold(1, |n: u64, &c| n.saturating_mul(c));
        if width > gap(above.len() + 1).max(below.size.saturating_mul(16)) {
            (first..end).for_each(|r| self.row(r, (0, below.size), gap, above, out));
            return;
        }
        let mut one = Vec::new();
        below.within(&start, &count, 0, &mut one);
        let step = (SPANNED_MAX / width).max(1);
        for row in (first..end).step_by(step as usize) {
            let rows = step.min(end - row);
            let ranges = |r: u64| one.iter().map(move |k| (k.0 + r * width, k.1 + r * width));
            out.push(Piece {
                start: [above.as_slice(), &[self.start + row], &start].concat(),
                count: [vec![1; above.len()], vec![rows], count.clone()].concat(),
                keep: (0..rows).flat_map(ranges).collect(),
                along: None,
            });
        }
    }

    /// The pieces for a range of the places in the `row`-th step of this span.
    fn row(
        &self,
        row: u64,
        range: (u64, u64),
        gap: &dyn Fn(usize) -> u64,
        above: &mut Vec<u64>,
        out: &mut Vec<Piece>,
    ) {
        let below = self.below.as_ref().expect("a row of one value is never cut");
        above.push(self.start + row);
        below.collect(range, gap, above, out);
        above.pop();
    }
}

/// A box of a dataset that is read at once.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub start: Vec<u64>,
    pub count: Vec<u64>,
    /// What of it is wanted, as ranges of its values in the order they are stored in; all
    /// where this is empty.
    pub keep: Vec<(u64, u64)>,
    /// The dimension along which rows may be added to it.
    along: Option<usize>,
}

/// A piece is not made larger than this many values to span what is not wanted.
const SPANNED_MAX: u64 = 1 << 22;

impl Spans {
    fn add(&mut self, start: u64, end: u64, below: Option<std::sync::Arc<Spans>>) -> Result<()> {
        let inner = below.as_ref().map_or(1, |b| b.size);
        if end <= start || inner == 0 {
            return Ok(());
        }
        let size = (end - start).checked_mul(inner).ok_or_else(damaged)?;
        let before = self.size;
        self.size = before.checked_add(size).ok_or_else(damaged)?;
        match self.list.last_mut() {
            Some(last) if last.end == start && last.below == below => last.end = end,
            _ => self.list.push(Span { start, end, before, below }),
        }
        Ok(())
    }

    /// The ranges of each dimension, all with all.
    fn product(ranges: Vec<Vec<(u64, u64)>>) -> Result<Spans> {
        let mut below = None;
        for list in ranges.into_iter().rev() {
            let mut spans = Spans::default();
            for (start, end) in list {
                spans.add(start, end, below.clone())?;
            }
            below = Some(std::sync::Arc::new(spans));
        }
        Ok(below.map_or_else(Spans::default, std::sync::Arc::unwrap_or_clone))
    }

    /// Every place in any of the boxes, from dimension `d` on.
    fn of_boxes(mut boxes: Vec<&(Vec<u64>, Vec<u64>)>, d: usize) -> Result<Spans> {
        let Some(rank) = boxes.first().map(|b| b.0.len()) else { return Ok(Spans::default()) };
        boxes.sort_by_key(|b| b.0[d]);
        let mut edges = Vec::with_capacity(2 * boxes.len());
        for (first, last) in &boxes {
            let end = last[d].checked_add(1).filter(|&e| e > first[d]).ok_or_else(damaged)?;
            edges.extend([first[d], end]);
        }
        edges.sort_unstable();
        edges.dedup();
        let mut out = Spans::default();
        let mut coming = boxes.into_iter().peekable();
        let mut here: Vec<&(Vec<u64>, Vec<u64>)> = Vec::new();
        for edge in edges.windows(2) {
            here.retain(|b| b.1[d] >= edge[0]);
            while let Some(b) = coming.next_if(|b| b.0[d] <= edge[0]) {
                here.push(b);
            }
            if here.is_empty() {
                continue;
            }
            let below = match d + 1 < rank {
                true => Some(std::sync::Arc::new(Spans::of_boxes(here.clone(), d + 1)?)),
                false => None,
            };
            out.add(edge[0], edge[1], below)?;
        }
        Ok(out)
    }

    /// Whether every place is within this shape.
    pub fn fits(&self, shape: &[u64]) -> bool {
        let Some((&n, rest)) = shape.split_first() else { return self.size == 0 };
        let mut checked: Option<&std::sync::Arc<Spans>> = None;
        self.list.iter().all(|s| {
            let Some(below) = &s.below else { return s.end <= n };
            // Mostly the same for every span.
            let known = checked.is_some_and(|c| std::sync::Arc::ptr_eq(c, below));
            checked = Some(below);
            s.end <= n && (known || below.fits(rest))
        })
    }

    /// The places along dimension `axis`, where there is but one along each of the others:
    /// first, end, and how many places are before them.
    pub fn line(&self, axis: usize) -> Result<Vec<(u64, u64, u64)>> {
        if axis > 0 {
            return match self.list.as_slice() {
                [] => Ok(Vec::new()),
                [Span { start: 0, end: 1, below: Some(below), .. }] => below.line(axis - 1),
                _ => Err(damaged()),
            };
        }
        self.list
            .iter()
            .map(|s| match s.inner() {
                1 => Ok((s.start, s.end, s.before)),
                _ => Err(damaged()),
            })
            .collect()
    }

    /// The box this is, as its start and size along each dimension; None where it is several.
    fn whole(&self) -> Option<(Vec<u64>, Vec<u64>)> {
        let (mut start, mut count) = (Vec::new(), Vec::new());
        let mut at = self;
        loop {
            let [only] = at.list.as_slice() else { return None };
            start.push(only.start);
            count.push(only.end - only.start);
            match &only.below {
                Some(below) => at = below,
                None => return Some((start, count)),
            }
        }
    }

    /// The smallest box around all places from here on: its start and size along each
    /// dimension.
    fn hull(&self) -> (Vec<u64>, Vec<u64>) {
        fn widen(s: &Spans, d: usize, start: &mut Vec<u64>, end: &mut Vec<u64>) {
            let (Some(first), Some(last)) = (s.list.first(), s.list.last()) else { return };
            if d == start.len() {
                start.push(first.start);
                end.push(last.end);
            }
            (start[d], end[d]) = (start[d].min(first.start), end[d].max(last.end));
            s.list.iter().flat_map(|s| &s.below).for_each(|b| widen(b, d + 1, start, end));
        }
        let (mut start, mut end) = (Vec::new(), Vec::new());
        widen(self, 0, &mut start, &mut end);
        end.iter_mut().zip(&start).for_each(|(end, start)| *end -= start);
        (start, end)
    }

    /// The places as ranges of the values of the box `start`, `count`, the first of which is
    /// the value `at`.
    fn within(&self, start: &[u64], count: &[u64], at: u64, out: &mut Vec<(u64, u64)>) {
        let row: u64 = count[1..].iter().product();
        for s in &self.list {
            let place = |i: u64| at + (i - start[0]) * row;
            match &s.below {
                None => out.push((place(s.start), place(s.end))),
                Some(below) => (s.start..s.end)
                    .for_each(|i| below.within(&start[1..], &count[1..], place(i), out)),
            }
        }
    }

    /// The boxes to read for the places from the `range.0`-th up to the `range.1`-th, in
    /// order. Rows fewer than `gap` apart are read with what is between them: a value at a
    /// time would be far slower.
    pub fn pieces(&self, range: (u64, u64), gap: &dyn Fn(usize) -> u64) -> Vec<Piece> {
        let mut out = Vec::new();
        self.collect(range, gap, &mut Vec::new(), &mut out);
        out
    }

    fn collect(
        &self,
        (from, to): (u64, u64),
        gap: &dyn Fn(usize) -> u64,
        above: &mut Vec<u64>,
        out: &mut Vec<Piece>,
    ) {
        let mut seen: Option<&std::sync::Arc<Spans>> = None;
        let mut rest = Some((Vec::new(), Vec::new()));
        for s in &self.list[self.list.partition_point(|s| s.before + s.size() <= from)..] {
            if s.before >= to {
                break;
            }
            if let Some(below) = &s.below {
                if !seen.is_some_and(|c| std::sync::Arc::ptr_eq(c, below)) {
                    rest = below.whole();
                }
                seen = Some(below);
            }
            let inner = s.inner();
            let (lo, hi) = (from.max(s.before) - s.before, to.min(s.before + s.size()) - s.before);
            // The rows that are wanted whole, and what is wanted of the ones around them.
            let (first, end) = (lo.div_ceil(inner), hi / inner);
            if first > end {
                s.row(end, (lo - end * inner, hi - end * inner), gap, above, out);
                continue;
            }
            if first * inner > lo {
                s.row(first - 1, (lo - (first - 1) * inner, inner), gap, above, out);
            }
            match &rest {
                _ if first == end => {}
                Some(rest) => add_rows(out, above, (s.start + first, s.start + end), rest, gap),
                None => s.rows((first, end), gap, above, out),
            }
            if end * inner < hi {
                s.row(end, (0, hi - end * inner), gap, above, out);
            }
        }
    }
}

/// The rows `rows` of the box `rest`, at `above` along the dimensions before: added to the
/// last piece where they are near it.
fn add_rows(
    out: &mut Vec<Piece>,
    above: &[u64],
    rows: (u64, u64),
    rest: &(Vec<u64>, Vec<u64>),
    gap: &dyn Fn(usize) -> u64,
) {
    let d = above.len();
    let inner = rest.1.iter().fold(1, |n: u64, &c| n.saturating_mul(c));
    if let Some(last) = out.last_mut().filter(|l| l.along == Some(d)) {
        let end = last.start[d] + last.count[d];
        let near = last.start[..d] == *above
            && last.start[d + 1..] == rest.0
            && last.count[d + 1..] == rest.1
            && rows.0 >= end
            && rows.0 - end <= gap(d)
            && (rows.1 - last.start[d]).saturating_mul(inner) <= SPANNED_MAX;
        if near {
            if last.keep.is_empty() {
                last.keep.push((0, last.count[d] * inner));
            }
            let first = last.start[d];
            last.keep.push(((rows.0 - first) * inner, (rows.1 - first) * inner));
            last.count[d] = rows.1 - first;
            return;
        }
    }
    let mut start = above.to_vec();
    start.push(rows.0);
    start.extend(&rest.0);
    let mut count = vec![1; d];
    count.push(rows.1 - rows.0);
    count.extend(&rest.1);
    out.push(Piece { start, count, keep: Vec::new(), along: Some(d) });
}

// --- the file's structures ------------------------------------------------------------------

/// Bytes taken from the front, one after the other.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(n).ok_or_else(damaged)?;
        self.0 = rest;
        Ok(taken)
    }

    fn uint(&mut self, width: usize) -> Result<u64> {
        let bytes = self.take(width)?;
        Ok(bytes.iter().rev().fold(0, |n, &b| n << 8 | u64::from(b)))
    }

    /// A count or a block: no end where every bit is set.
    fn limit(&mut self, width: usize) -> Result<u64> {
        let n = self.uint(width)?;
        let none = u64::MAX >> (64 - 8 * width as u32);
        Ok(if n == none { UNLIMITED } else { n })
    }

    /// A text that ends with a zero.
    fn text(&mut self) -> Result<String> {
        let end = self.0.iter().position(|&b| b == 0).ok_or_else(damaged)?;
        let text = String::from_utf8_lossy(self.take(end)?).into_owned();
        self.take(1)?;
        Ok(text)
    }

    fn selection(&mut self) -> Result<Selection> {
        let kind = self.uint(4)?;
        let version = self.uint(4)?;
        match kind {
            0 | 3 => {
                self.take(8)?;
                return Ok(if kind == 0 { Selection::Nothing } else { Selection::All });
            }
            2 => {}
            _ => return Err(damaged()),
        }
        let (regular, width) = match version {
            1 => {
                self.take(8)?;
                (false, 4)
            }
            2 => {
                let flags = self.uint(1)?;
                self.take(4)?;
                (flags & 1 == 1, 8)
            }
            3 => {
                let flags = self.uint(1)?;
                (flags & 1 == 1, self.uint(1)? as usize)
            }
            _ => return Err(damaged()),
        };
        let rank = self.uint(4)? as usize;
        if !matches!(width, 2 | 4 | 8) || !(1..=32).contains(&rank) {
            return Err(damaged());
        }
        if regular {
            let mut steps = Vec::with_capacity(rank);
            for _ in 0..rank {
                let (start, stride) = (self.uint(width)?, self.uint(width)?);
                let (count, block) = (self.limit(width)?, self.limit(width)?);
                // One without an end has no second after it.
                let overlapping = count > 1 && (block == UNLIMITED || block > stride);
                if stride == 0 || overlapping {
                    return Err(damaged());
                }
                steps.push(Steps { start, stride, count, block });
            }
            if steps.iter().filter(|s| s.is_unlimited()).count() > 1 {
                return Err(damaged());
            }
            return Ok(Selection::Steps(steps));
        }
        let count = self.uint(width)? as usize;
        let all = count.checked_mul(2 * rank * width).ok_or_else(damaged)?;
        let mut places = Bytes(self.take(all)?);
        let mut place = || (0..rank).map(|_| places.uint(width)).collect::<Result<Vec<u64>>>();
        (0..count).map(|_| Ok((place()?, place()?))).collect::<Result<_>>().map(Selection::Boxes)
    }
}

/// How wide the file writes addresses and lengths, and where it counts addresses from.
struct Widths {
    address: usize,
    length: usize,
    base: u64,
}

impl Widths {
    fn of(file: &hdf5_pure::File) -> Result<Widths> {
        let top = file.superblock();
        let root = file.resolve_address(top.root_group_address).map_err(|e| err(e.into()))?;
        Ok(Widths {
            address: usize::from(top.offset_size.get()),
            length: usize::from(top.length_size.get()),
            base: root.get() - top.root_group_address.get(),
        })
    }
}

/// An object header longer than this many parts is damaged.
const HEADER_PARTS_MAX: usize = 4096;

/// Every message of the object header at `at`: its type, whether it is kept elsewhere, and
/// its bytes. None where there is no object header.
fn messages<'a>(bytes: &'a Mapped, at: u64, w: &Widths) -> Option<Vec<(u64, bool, &'a [u8])>> {
    let slice = |at: u64, len: u64| bytes.slice(at, usize::try_from(len).ok()?).ok();
    let mut prefix = Bytes(slice(at, bytes.size().checked_sub(at)?.min(64))?);
    let mut parts: Vec<(u64, u64)> = Vec::new();
    // What is before each message's bytes: the widths of its type and its size, and how much
    // after its flags.
    let new = prefix.0.starts_with(b"OHDR");
    let (kind, after) = if new {
        prefix.take(4).ok()?;
        let (version, flags) = (prefix.uint(1).ok()?, prefix.uint(1).ok()?);
        let times = if flags & 0x20 != 0 { 16 } else { 0 };
        let limits = if flags & 0x10 != 0 { 4 } else { 0 };
        prefix.take(times + limits).ok()?;
        let width = 1 << (flags & 3);
        let size = prefix.uint(width).ok()?;
        if version != 2 {
            return None;
        }
        parts.push((at + (4 + 2 + times + limits + width) as u64, size));
        (1, if flags & 4 != 0 { 2 } else { 0 })
    } else {
        if prefix.take(2).ok()? != [1, 0] {
            return None;
        }
        prefix.take(6).ok()?;
        parts.push((at + 16, prefix.uint(4).ok()?));
        (2, 3)
    };
    let mut out = Vec::new();
    let mut next = 0;
    while let Some(&(at, size)) = parts.get(next) {
        next += 1;
        let mut part = Bytes(slice(at, size)?);
        // Less than a message is left unused.
        while part.0.len() >= kind + 3 + after {
            let (of, size) = (part.uint(kind).ok()?, part.uint(2).ok()?);
            let flags = part.uint(1).ok()?;
            part.take(after).ok()?;
            let message = part.take(size as usize).ok()?;
            if of == 0x10 {
                let mut m = Bytes(message);
                let at = m.uint(w.address).ok()?.checked_add(w.base)?;
                let size = m.uint(w.length).ok()?;
                // Between its signature and its checksum.
                let (ahead, around) = if new { (4, 8) } else { (0, 0) };
                parts.push((at.checked_add(ahead)?, size.checked_sub(around)?));
                if parts.len() > HEADER_PARTS_MAX {
                    return None;
                }
            }
            out.push((of, flags & 2 != 0, message));
        }
    }
    Some(out)
}

/// The object `index` of the global heap at `at`.
fn heap_object<'a>(bytes: &'a Mapped, at: u64, index: u64, w: &Widths) -> Result<&'a [u8]> {
    let slice = |at: u64, len: u64| {
        let len = usize::try_from(len).map_err(|_| damaged())?;
        bytes.slice(at, len).map_err(|e| err(e.into()))
    };
    let top = 8 + w.length as u64;
    let mut head = Bytes(slice(at, top)?);
    if head.take(5)? != b"GCOL\x01" {
        return Err(damaged());
    }
    head.take(3)?;
    let size = head.uint(w.length)?;
    let mut heap = Bytes(slice(at + top, size.checked_sub(top).ok_or_else(damaged)?)?);
    loop {
        let here = heap.uint(2)?;
        heap.take(6)?;
        let size = heap.uint(w.length)? as usize;
        if here == 0 {
            return Err(damaged());
        }
        if here == index {
            return heap.take(size);
        }
        heap.take(size.checked_next_multiple_of(8).ok_or_else(damaged)?)?;
    }
}

fn mappings(block: &[u8], w: &Widths) -> Result<Vec<Mapping>> {
    let mut b = Bytes(block);
    let version = b.uint(1)?;
    if version > 1 {
        return Err(Error::Unsupported(format!(
            "a virtual dataset whose parts are written down in a newer way (version {version})"
        )));
    }
    let count = b.uint(w.length)?;
    let mut out: Vec<Mapping> = Vec::new();
    for _ in 0..count {
        let flags = if version == 1 { b.uint(1)? } else { 0 };
        // A name that is the same as one before it is given as that one's number.
        let before = |b: &mut Bytes, out: &[Mapping], name: fn(&Mapping) -> &Name| {
            let i = usize::try_from(b.uint(w.length)?).map_err(|_| damaged())?;
            out.get(i).map(|m| name(m).clone()).ok_or_else(damaged)
        };
        let file = match flags {
            f if f & 4 != 0 => Name::of("."),
            f if f & 1 != 0 => before(&mut b, &out, |m| &m.file)?,
            _ => Name::of(&b.text()?),
        };
        let dataset = match flags & 2 != 0 {
            true => before(&mut b, &out, |m| &m.dataset)?,
            false => Name::of(&b.text()?),
        };
        out.push(Mapping { file, dataset, source: b.selection()?, target: b.selection()? });
    }
    Ok(out)
}

/// A fill value as a message of the object header holds it, of either type there is.
fn fill_of(kind: u64, message: &[u8]) -> Option<Vec<u8>> {
    let mut m = Bytes(message);
    if kind == 5 {
        let version = m.uint(1).ok()?;
        let defined = match version {
            1 | 2 => {
                m.take(2).ok()?;
                m.uint(1).ok()? != 0
            }
            3 => m.uint(1).ok()? & 0x20 != 0,
            _ => false,
        };
        if !defined {
            return None;
        }
    }
    let size = m.uint(4).ok()? as usize;
    let value = m.take(size).ok()?;
    (!value.is_empty()).then(|| value.to_vec())
}

impl Virtual {
    /// What the dataset at `path` is made of; None where it is not a virtual one.
    pub fn of(at: &Opened, path: &str) -> Result<Option<Virtual>> {
        let w = Widths::of(&at.file)?;
        // The crate does not say where the dataset's object header is, but reads it last.
        let (data, reads) = followed(|| at.file.dataset(path));
        data.map_err(err)?;
        let header = reads.into_iter().rev().find_map(|place| {
            let messages = messages(&at.bytes, place, &w)?;
            messages.iter().any(|m| m.0 == 8).then_some(messages)
        });
        let header = header.ok_or_else(damaged)?;
        let layout = header.iter().find(|m| m.0 == 8).expect("looked for above").2;
        // Virtual ones came with version 4 of the message, and are class 3.
        if layout.len() < 2 || layout[0] < 4 || layout[1] != 3 {
            return Ok(None);
        }
        let mut place = Bytes(&layout[2..]);
        let (heap, index) = (place.uint(w.address)?, place.uint(4)?);
        let none = u64::MAX >> (64 - 8 * w.address as u32);
        let list = match heap == none {
            true => Vec::new(),
            false => {
                let heap = heap.checked_add(w.base).ok_or_else(damaged)?;
                mappings(heap_object(&at.bytes, heap, index, &w)?, &w)?
            }
        };
        // The newer of the two messages first.
        let fill = [5, 4].into_iter().find_map(|kind| {
            let (.., message) = header.iter().find(|m| m.0 == kind && !m.1)?;
            fill_of(kind, message)
        });
        Ok(Some(Virtual { mappings: list, fill }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(start: u64, stride: u64, count: u64, block: u64) -> Steps {
        Steps { start, stride, count, block }
    }

    /// Every place of a selection, one by one.
    fn every(s: &Spans, above: &[u64], out: &mut Vec<Vec<u64>>) {
        for span in &s.list {
            for at in span.start..span.end {
                let here = [above, &[at]].concat();
                match &span.below {
                    Some(below) => every(below, &here, out),
                    None => out.push(here),
                }
            }
        }
    }

    fn places(s: &Spans) -> Vec<Vec<u64>> {
        let mut out = Vec::new();
        every(s, &[], &mut out);
        assert_eq!(out.len() as u64, s.size);
        assert!(out.is_sorted(), "{out:?}");
        out
    }

    #[test]
    fn names_take_the_number_of_a_block() {
        assert_eq!(Name::of("part_%b.h5").with(12), "part_12.h5");
        assert_eq!(Name::of("%b/%b").with(3), "3/3");
        let plain = Name::of("100%% of %it.h5");
        assert!(!plain.is_numbered());
        assert_eq!(plain.with(1), "100% of %it.h5");
    }

    #[test]
    fn extents_and_places_are_opposites() {
        for s in [steps(3, 5, UNLIMITED, 2), steps(2, 1, 1, UNLIMITED), steps(0, 4, UNLIMITED, 4)] {
            assert_eq!(s.extent_of(0), Some(0));
            for n in 1..40 {
                let extent = s.extent_of(n).unwrap();
                assert_eq!((s.picked(extent), s.picked(extent - 1)), (n, n - 1), "{s:?} {n}");
                let found: u64 = s.ranges(extent).unwrap().iter().map(|r| r.1 - r.0).sum();
                assert_eq!(found, n, "{s:?}");
            }
        }
        assert_eq!(steps(1, 10, 3, 2).picked(1000), 6);
        assert_eq!(steps(u64::MAX - 1, u64::MAX, UNLIMITED, 5).extent_of(99), None);
        assert!(steps(0, 2, 1 << 40, 1).ranges(0).is_err(), "too many to list");
    }

    #[test]
    fn boxes_are_taken_together() {
        let at = |a: [u64; 2], b: [u64; 2]| (a.to_vec(), b.to_vec());
        // Two that overlap, and one by itself, in no order.
        let boxes = vec![at([5, 0], [5, 1]), at([0, 0], [2, 2]), at([1, 1], [3, 4])];
        let spans = Selection::Boxes(boxes.clone()).places(&[9, 9]).unwrap();
        let mut want = Vec::new();
        for (a, b) in &boxes {
            for x in a[0]..=b[0] {
                want.extend((a[1]..=b[1]).map(|y| vec![x, y]));
            }
        }
        want.sort();
        want.dedup();
        assert_eq!(places(&spans), want);
        assert!(spans.fits(&[6, 5]) && !spans.fits(&[5, 5]) && !spans.fits(&[6, 4]));
        // As the older files write steps down, and as the newer ones do.
        let listed = (0..4).map(|i| at([3 * i, 2], [3 * i, 2])).collect();
        let listed = Selection::Boxes(listed).places(&[10, 4]).unwrap();
        let stepped = Selection::Steps(vec![steps(0, 3, 4, 1), steps(2, 1, 1, 1)]);
        assert_eq!(listed, stepped.places(&[10, 4]).unwrap());
    }

    #[test]
    fn pieces_hold_what_is_asked_for_in_order() {
        let shape = [6, 5, 7];
        let box_of = |a: [u64; 3], b: [u64; 3]| (a.to_vec(), b.to_vec());
        let selections = [
            Selection::All,
            Selection::Steps(vec![steps(1, 1, 1, 4), steps(2, 1, 1, 1), steps(3, 1, 1, 1)]),
            Selection::Steps(vec![steps(0, 2, 3, 1), steps(1, 1, 1, 3), steps(0, 3, 2, 2)]),
            Selection::Steps(vec![steps(0, 1, 1, 6), steps(0, 2, 2, 1), steps(0, 1, 1, 7)]),
            Selection::Boxes(vec![
                box_of([0, 0, 0], [1, 2, 3]),
                box_of([1, 1, 1], [4, 1, 5]),
                box_of([5, 4, 6], [5, 4, 6]),
            ]),
        ];
        for selection in selections {
            let spans = selection.places(&shape).unwrap();
            let all = places(&spans);
            for gap in [0, 1, 100] {
                for from in 0..spans.size {
                    for to in from..=spans.size {
                        let mut got: Vec<Vec<u64>> = Vec::new();
                        for p in spans.pieces((from, to), &|_| gap) {
                            let mut n = 0;
                            let kept = |n: u64| {
                                p.keep.is_empty() || p.keep.iter().any(|k| (k.0..k.1).contains(&n))
                            };
                            for x in 0..p.count[0] {
                                for y in 0..p.count[1] {
                                    for z in 0..p.count[2] {
                                        if kept(n) {
                                            let at = [x, y, z];
                                            got.push((0..3).map(|i| p.start[i] + at[i]).collect());
                                        }
                                        n += 1;
                                    }
                                }
                            }
                        }
                        assert_eq!(got, all[from as usize..to as usize], "{selection:?}");
                    }
                }
            }
        }
        // A value in every three, read in one go.
        let third = Selection::Steps(vec![steps(0, 3, 1000, 1)]).places(&[3000]).unwrap();
        assert_eq!(third.pieces((0, 1000), &|_| 10).len(), 1);
        assert_eq!(third.pieces((0, 1000), &|_| 1).len(), 1000);
        // Two columns that lie apart, too, unless they are very far apart.
        let apart = vec![steps(0, 1, 1, 500), steps(0, 2, 2, 1)];
        let apart = Selection::Steps(apart).places(&[500, 9]).unwrap();
        assert_eq!(apart.pieces((0, 1000), &|_| 1).len(), 1);
        let far = vec![steps(0, 1, 1, 500), steps(0, 5000, 2, 1)];
        let far = Selection::Steps(far).places(&[500, 9000]).unwrap();
        assert_eq!(far.pieces((0, 1000), &|_| 1).len(), 1000);
    }

    #[test]
    fn selections_are_read_in_every_version() {
        let le = |width: usize, values: &[u64]| -> Vec<u8> {
            values.iter().flat_map(|v| v.to_le_bytes()[..width].to_vec()).collect()
        };
        let one = [le(4, &[2, 1, 0, 0, 1, 2]), le(4, &[0, 1, 6, 6])].concat();
        let want = Selection::Boxes(vec![(vec![0], vec![1]), (vec![6], vec![6])]);
        assert_eq!(Bytes(&one).selection().unwrap(), want);
        let two = [le(4, &[2, 2]), vec![1], le(4, &[0, 1]), le(8, &[4, 2, u64::MAX, 1])].concat();
        assert_eq!(
            Bytes(&two).selection().unwrap(),
            Selection::Steps(vec![steps(4, 2, UNLIMITED, 1)])
        );
        let three = [le(4, &[2, 3]), vec![1, 2], le(4, &[1]), le(2, &[4, 9, 3, 2])].concat();
        assert_eq!(Bytes(&three).selection().unwrap(), Selection::Steps(vec![steps(4, 9, 3, 2)]));
        assert_eq!(Bytes(&le(4, &[3, 1, 0, 0])).selection().unwrap(), Selection::All);
        for cut in 0..three.len() {
            assert!(Bytes(&three[..cut]).selection().is_err());
        }
    }
}
