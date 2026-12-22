//! How a text table is written, seen from how it begins: what is between its cells, whether its
//! numbers have a decimal comma, which line has the names of the columns, and what is before that.

use std::collections::HashSet;
use std::ops::Range;

use tsmodel::Unit;

use super::cell;
use super::rows::Splitter;

/// What can be between two cells.
const DELIMITERS: [u8; 4] = [b'\t', b';', b',', b'|'];
/// What a line begins with that is a remark, where one does.
const REMARKS: [u8; 2] = [b'#', b'%'];
/// So many rows are looked at.
const ROWS_MOST: usize = 400;
/// The first row of values is one after which so many have nothing but values.
const CLEAR: usize = 3;
/// In a table of more rows than this a few of them may have something else.
const LONG: usize = 10;
/// So much of what is before the table is kept.
const BEFORE_MOST: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub splitter: Splitter,
    /// Numbers have a decimal comma.
    pub comma: bool,
    /// Lines that begin with this are not of the table.
    pub remark: Option<u8>,
    /// Where the first row of values begins.
    pub begin: usize,
    /// What the columns are called, as far as the file says it. There are as many as columns.
    pub names: Vec<Option<String>>,
    pub units: Vec<Option<String>>,
    /// The line with the names, counted from one.
    pub named_in: Option<usize>,
    /// What is written before the table, and between the names and the values.
    pub before: Vec<(String, String)>,
}

/// A line of the text and its cells.
struct Line {
    /// Its number, counted from one.
    number: usize,
    at: usize,
    cells: Vec<Range<usize>>,
    remark: bool,
}

/// What a cell is, as far as it matters for telling values from names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Missing,
    Value,
    Text,
}

fn sort_of(cell: &[u8], comma: bool) -> Sort {
    let bare = cell::bare(cell);
    let is_value = || {
        cell::number(bare, comma).is_some()
            || cell::clock(bare).is_some()
            || cell::stamp(bare, false).or_else(|| cell::stamp(bare, true)).is_some()
            || cell::truth(bare).is_some()
    };
    match bare {
        _ if cell::is_missing(bare) => Sort::Missing,
        _ if is_value() => Sort::Value,
        _ => Sort::Text,
    }
}

/// How the table in `text` is written, or None if there is none in it. It is how a file begins,
/// and all of it if `whole`. `sure` says that it is a table, by what the file is called: then one
/// of texts alone is one, and one of a single column.
pub fn look(text: &[u8], whole: bool, sure: bool) -> Option<Look> {
    if !is_text(text) {
        return None;
    }
    let newline = if text.contains(&b'\n') { b'\n' } else { b'\r' };
    // What a spreadsheet writes for itself.
    let first = text.split(|&b| b == newline).next().unwrap_or_default().trim_ascii();
    let told = match first {
        [s @ .., delimiter] if s.eq_ignore_ascii_case(b"sep=") => Some(*delimiter),
        _ => None,
    };
    let from = told.map_or(0, |_| text.iter().position(|&b| b == newline).map_or(0, |n| n + 1));

    let mut best: Option<(f64, Found)> = None;
    let candidates: &[u8] = told.as_ref().map_or(&DELIMITERS, std::slice::from_ref);
    for &delimiter in candidates {
        for multiline in [false, true] {
            let splitter = Splitter { delimiter, newline, multiline };
            let (lines, open) = lines_of(text, whole, from, splitter);
            // The second way is one only if it closes all of the quotes.
            if multiline && open {
                break;
            }
            let Some((share, found)) = Found::of(text, splitter, lines, told.is_some()) else {
                continue;
            };
            let more = |&(least, ref best): &(f64, Found)| {
                share > least
                    || (multiline && best.splitter.delimiter == delimiter && share == least)
            };
            if best.as_ref().is_none_or(more) {
                best = Some((share, found));
            }
            if !open {
                break;
            }
        }
    }
    let found = best.filter(|(share, _)| *share >= 0.5).map(|(_, found)| found);
    let found = match found {
        Some(found) => found,
        None if sure => {
            let splitter = Splitter { delimiter: b',', newline, multiline: false };
            Found::single(text, splitter, lines_of(text, whole, from, splitter).0)?
        }
        None => return None,
    };
    let (look, values) = found.read(text);
    // A text is a table to those who did not say so if there is something to plot in it.
    (sure || values).then_some(look)
}

/// Whether these bytes are a text: programs' own files have zeros in them, which no text has.
fn is_text(text: &[u8]) -> bool {
    let odd = |b: &&u8| **b < b' ' && !matches!(**b, b'\t' | b'\n' | b'\r' | 0x0c | 0x1b);
    !text.trim_ascii().is_empty()
        && !text.contains(&0)
        && text.iter().filter(odd).count() * 1000 <= text.len()
}

/// The first lines there are, those that are empty left out, and whether a quote is open in one.
fn lines_of(text: &[u8], whole: bool, from: usize, splitter: Splitter) -> (Vec<Line>, bool) {
    let (mut lines, mut any_open) = (Vec::new(), false);
    let mut number = 1 + usize::from(from > 0);
    let mut at = from;
    while at < text.len() && lines.len() < ROWS_MOST {
        let mut cells = Vec::new();
        let end = splitter.row(text, at, usize::MAX, &mut cells);
        // The last line of a part may go on after it.
        if end.next == text.len() && !whole && !lines.is_empty() {
            break;
        }
        any_open |= end.open;
        let line = &text[at..end.next];
        if !line.trim_ascii().is_empty() {
            let begins = line.trim_ascii_start().first();
            let remark = begins.is_some_and(|b| REMARKS.contains(b));
            lines.push(Line { number, at, cells, remark });
        }
        number += line.iter().filter(|&&b| b == splitter.newline).count();
        at = end.next;
    }
    (lines, any_open)
}

/// A table in the lines, for one way to split them.
struct Found {
    splitter: Splitter,
    lines: Vec<Line>,
    /// The lines the table has, remarks among them, its names still in it.
    table: Range<usize>,
    columns: usize,
    comma: bool,
}

impl Found {
    /// The table that has the most rows of one length, and how much speaks for it: how many of
    /// the lines from its first one are of it, and how many of their cells have values. `told`,
    /// that the file says itself what is between its cells.
    fn of(text: &[u8], splitter: Splitter, lines: Vec<Line>, told: bool) -> Option<(f64, Found)> {
        let of_table = |l: &&Line| !l.remark && l.cells.len() > 1;
        let lengths = || lines.iter().filter(of_table).map(|l| l.cells.len());
        let count = |n: usize| lengths().filter(|&l| l == n).count();
        let columns = lengths().max_by_key(|&n| (count(n), n))?;
        // From the first line after which nearly all are like it.
        let mut after = 0;
        let mut like = 0;
        let mut start = None;
        for (i, line) in lines.iter().enumerate().rev().filter(|(_, l)| !l.remark) {
            // The last one may be cut short where the file ends.
            if i + 1 == lines.len() && line.cells.len() < columns {
                continue;
            }
            after += 1;
            if line.cells.len() == columns {
                like += 1;
                if like * 10 >= after * 9 {
                    start = Some(i);
                }
            }
        }
        let start = start?;
        let rows = lines[start..].iter().filter(|l| !l.remark);
        let (all, mut fit) = (rows.clone().count(), 0);
        let table: Vec<&Line> = rows.filter(|l| l.cells.len() == columns).collect();
        fit += table.len();
        let comma = has_comma(text, splitter.delimiter, &table);
        // The first of them may have the names.
        let judged = if table.len() > 2 { &table[1..] } else { &table[..] };
        let cells = judged.iter().flat_map(|l| &l.cells);
        let (mut values, mut n) = (0, 0);
        for cell in cells {
            n += 1;
            values += usize::from(sort_of(&text[cell.clone()], comma) != Sort::Text);
        }
        let share = fit as f64 / all as f64;
        let share = share * (0.55 + 0.45 * values as f64 / n.max(1) as f64);
        let share = if told { 1.0 + share } else { share };
        let table = start..lines.len();
        Some((share, Found { splitter, lines, table, columns, comma }))
    }

    /// All the lines as a table of one column.
    fn single(text: &[u8], splitter: Splitter, lines: Vec<Line>) -> Option<Found> {
        let start = lines.iter().position(|l| !l.remark)?;
        let rows: Vec<&Line> = lines[start..].iter().filter(|l| !l.remark).collect();
        let comma = has_comma(text, splitter.delimiter, &rows);
        let table = start..lines.len();
        Some(Found { splitter, table, columns: 1, comma, lines })
    }

    /// What its first lines say, and whether any of its columns has values.
    fn read(self, text: &[u8]) -> (Look, bool) {
        let Found { splitter, lines, table, columns, comma } = self;
        let sort = |line: &Line, i: usize| {
            line.cells.get(i).map_or(Sort::Missing, |c| sort_of(&text[c.clone()], comma))
        };
        let rows: Vec<&Line> = lines[table.clone()].iter().filter(|l| !l.remark).collect();
        // Which columns have values, going by the rows from one on. A few of a long table may say
        // something else; of a short one, each counts.
        let valued = |from: usize, most: f64| -> Vec<bool> {
            let rows = &rows[from.min(rows.len())..];
            let column = |i: usize| {
                let all = || rows.iter().map(|row| sort(row, i));
                let values = all().filter(|&s| s == Sort::Value).count();
                let texts = all().filter(|&s| s == Sort::Text).count();
                values > 0 && texts as f64 <= most * (values + texts) as f64
            };
            (0..columns).map(column).collect()
        };
        let total = |of: &Vec<bool>| of.iter().filter(|&&v| v).count();
        let values = if rows.len() > LONG {
            valued(rows.len() / 2, 0.2)
        } else {
            // The fewest rows left out after which the most columns have values.
            let of = (0..rows.len().max(1)).map(|from| valued(from, 0.0));
            of.reduce(|best, now| if total(&now) > total(&best) { now } else { best })
                .unwrap_or_default()
        };
        let any = total(&values) > 0;
        let named = |line: &Line| (0..columns).any(|i| values[i] && sort(line, i) == Sort::Text);
        let has_value =
            |line: &Line| (0..columns).any(|i| values[i] && sort(line, i) == Sort::Value);
        let cell = |line: &Line, i: usize| -> Option<String> {
            let text = cell::text(&text[line.cells.get(i)?.clone()]).into_owned();
            // Of several lines, in one.
            let words: Vec<&str> = text.split_whitespace().collect();
            Some(words.join(" ")).filter(|s| !s.is_empty())
        };

        // The rows from the names on that have no values, by where they begin and end. What a
        // spreadsheet has before its table has as many cells as that, most of them empty: the
        // names are where the most are not.
        let mut head = 0..0;
        if any {
            let clear = |i: usize| !rows[i..].iter().take(CLEAR).any(|row| named(row));
            let end = (0..rows.len()).find(|&i| clear(i)).unwrap_or(rows.len());
            let full = |i: usize| (0..columns).filter(|&c| cell(rows[i], c).is_some()).count();
            if let Some(names) = (0..end).max_by_key(|&i| (full(i), std::cmp::Reverse(i))) {
                // One with values after them has a wrong one among those.
                let below = (names + 1..end).find(|&i| has_value(rows[i]));
                head = names..below.unwrap_or(end);
            }
        } else if let [first, _, ..] = rows[..] {
            // Texts below texts: names if each column has one, and no other the same.
            let all: Vec<Option<String>> = (0..columns).map(|i| cell(first, i)).collect();
            let of: HashSet<&str> = all.iter().flatten().map(String::as_str).collect();
            head = 0..usize::from(of.len() == columns);
        }

        let mut out = Look {
            splitter,
            comma,
            remark: lines.iter().find(|l| l.remark).map(|l| text[l.at..].trim_ascii_start()[0]),
            begin: rows.get(head.end).map_or(text.len(), |l| l.at),
            names: vec![None; columns],
            units: vec![None; columns],
            named_in: None,
            before: Vec::new(),
        };
        let mut first = rows.get(head.start).map_or(0, |l| l.at);
        if !head.is_empty() {
            out.names = (0..columns).map(|i| cell(rows[head.start], i)).collect();
            out.named_in = Some(rows[head.start].number);
        } else if let Some((names, line)) =
            names_before(text, splitter, &lines[..table.start], columns)
        {
            // They are in a line that is not as long as the rows, or in a remark.
            first = line.at;
            out.names = names;
            out.named_in = Some(line.number);
        }
        // Of what is said of the columns besides, the units are what is known as units.
        let more: Vec<Vec<Option<String>>> = rows[head.clone()]
            .iter()
            .skip(1)
            .map(|line| (0..columns).map(|i| cell(line, i)).collect())
            .collect();
        let known = |row: &Vec<Option<String>>| {
            row.iter().flatten().filter(|u| Unit::from_raw(u).is_known()).count()
        };
        let units = (0..more.len()).max_by_key(|&i| (known(&more[i]), std::cmp::Reverse(i)));
        for line in lines.iter().take_while(|l| l.at < first).take(BEFORE_MOST) {
            out.before.extend(said(text, splitter, line));
        }
        for (i, row) in more.into_iter().enumerate() {
            if Some(i) == units {
                let bare = |u: String| {
                    let u = u.trim();
                    let inner = u.strip_prefix('[').and_then(|u| u.strip_suffix(']'));
                    let inner =
                        inner.or_else(|| u.strip_prefix('(').and_then(|u| u.strip_suffix(')')));
                    inner.unwrap_or(u).trim().to_owned()
                };
                out.units = row.into_iter().map(|u| u.map(bare).filter(|u| u != "-")).collect();
            } else {
                let line = &rows[head.start + 1 + i];
                let whole = row.into_iter().flatten().collect::<Vec<_>>().join(", ");
                out.before.push((format!("line {}", line.number), whole));
            }
        }
        (out, any)
    }
}

/// Whether the numbers in these rows have a decimal comma: more of them do than have a point.
fn has_comma(text: &[u8], delimiter: u8, rows: &[&Line]) -> bool {
    let (mut commas, mut points, mut grouped) = (0, 0, 0);
    for cell in rows.iter().flat_map(|l| &l.cells) {
        let bare = cell::bare(&text[cell.clone()]);
        let count = |b: u8| bare.iter().filter(|&&c| c == b).count();
        match (count(b','), count(b'.')) {
            (0, 1) => points += usize::from(cell::number(bare, false).is_some()),
            (1, 0) => {
                commas += usize::from(cell::number(bare, true).is_some());
                grouped += usize::from(cell::is_grouped(bare, b','));
            }
            _ => {}
        }
    }
    // Between commas a cell with one is in quotes, and may be a thousand and some: 1,234.
    let thousands = delimiter == b',' && grouped == commas;
    commas > points && !thousands
}

/// What the columns are called in the last line before the rows, if that can be: it has about as
/// many cells, or as many once what makes a remark of it is gone.
fn names_before<'a>(
    text: &[u8],
    splitter: Splitter,
    before: &'a [Line],
    columns: usize,
) -> Option<(Vec<Option<String>>, &'a Line)> {
    let line = before.last()?;
    let mut cells = Vec::new();
    let mut at = line.at;
    if line.remark {
        while text.get(at).is_some_and(|b| *b == b' ' || REMARKS.contains(b)) {
            at += 1;
        }
    }
    splitter.row(text, at, usize::MAX, &mut cells);
    // One more or less is what a delimiter at the end of the names, or of the rows, makes.
    let fits =
        if line.remark { cells.len() == columns } else { cells.len().abs_diff(columns) <= 1 };
    let names: Vec<String> =
        cells.iter().map(|c| cell::text(&text[c.clone()]).trim().to_owned()).collect();
    let some = names.iter().filter(|n| !n.is_empty()).count();
    let no_number = |n: &String| cell::number(n.as_bytes(), false).is_none();
    if !fits || (some < 2 && columns > 1) || some == 0 || !names.iter().all(no_number) {
        return None;
    }
    let name = |i: usize| names.get(i).filter(|n| !n.is_empty()).cloned();
    Some(((0..columns).map(name).collect(), line))
}

/// A line before the table, as a name and what it says of it: "Date: 2024-01-31", "Rate;100".
fn said(text: &[u8], splitter: Splitter, line: &Line) -> Option<(String, String)> {
    let cells: Vec<_> = line.cells.iter().map(|c| cell::text(&text[c.clone()])).collect();
    let cells: Vec<&str> = cells.iter().map(|c| c.trim()).filter(|c| !c.is_empty()).collect();
    let joined = cells.join(&format!("{} ", char::from(splitter.delimiter)));
    let whole = joined.trim_start_matches(|c: char| REMARKS.iter().any(|&r| c == char::from(r)));
    let whole = whole.trim();
    if whole.is_empty() {
        return None;
    }
    if let [name, value] = cells[..] {
        if !line.remark {
            return Some((name.trim_end_matches(':').to_owned(), value.to_owned()));
        }
    }
    let parts = whole.split_once(": ").or_else(|| whole.split_once('='));
    let parts = parts.map(|(name, value)| (name.trim(), value.trim()));
    match parts.filter(|(name, value)| !name.is_empty() && name.len() <= 60 && !value.is_empty()) {
        Some((name, value)) => Some((name.to_owned(), value.to_owned())),
        None => Some((format!("line {}", line.number), whole.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> Look {
        look(text.as_bytes(), true, true).unwrap_or_else(|| panic!("no table: {text}"))
    }

    /// What is between the cells, whether there is a decimal comma, the names, and the first row.
    fn brief(text: &str) -> (char, bool, Vec<String>, &str) {
        let look = of(text);
        let names = look.names.iter().map(|n| n.clone().unwrap_or("?".into())).collect();
        let row = text[look.begin..].lines().next().unwrap_or("");
        (char::from(look.splitter.delimiter), look.comma, names, row)
    }

    fn names(of: &[&str]) -> Vec<String> {
        of.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn what_is_between_the_cells_is_seen() {
        let cases = [
            ("t,v\n0,1.5\n1,2.5\n", ',', false),
            ("t;v\n0;1.5\n1;2.5\n", ';', false),
            ("t\tv\n0\t1.5\n1\t2.5\n", '\t', false),
            ("t|v\n0|1.5\n1|2.5\n", '|', false),
            // A decimal comma is not what cells are told apart by, however many there are.
            ("t;v;w\n0,0;1,5;2,5\n0,1;2,5;3,5\n", ';', true),
            ("t;v\n0,1;5\n0,2;6\n", ';', true),
            ("t\tv\n0,0\t1,5\n0,1\t2,5\n", '\t', true),
            ("\"t\",\"v\"\n\"0,0\",\"1,5\"\n\"0,1\",\"2,25\"\n", ',', true),
        ];
        for (text, delimiter, comma) in cases {
            let (d, c, n, _) = brief(text);
            assert_eq!((d, c, &n[..2]), (delimiter, comma, &names(&["t", "v"])[..]), "{text}");
        }
        // Thousands in quotes have no decimal comma.
        assert!(!of("t,v\n0,\"1,234\"\n1,\"2,345\"\n").comma);
        // A spreadsheet may say it.
        let (d, _, n, row) = brief("sep=;\na,b;c\n1,2;3\n");
        assert_eq!((d, n, row), (';', names(&["a,b", "c"]), "1,2;3"));
    }

    #[test]
    fn columns_are_named_by_the_first_row_if_it_has_names() {
        assert_eq!(brief("t,v\n0,1\n1,2\n").2, names(&["t", "v"]));
        assert_eq!(brief("0,1\n1,2\n").2, names(&["?", "?"]));
        assert_eq!(brief("0,1\n1,2\n").3, "0,1", "and then the first row has values");
        // Some of them can be numbers, or missing.
        assert_eq!(brief("time,1,2\n0,5,6\n1,7,8\n").2, names(&["time", "1", "2"]));
        assert_eq!(brief("t,,v\n0,1,2\n1,2,3\n").2, names(&["t", "?", "v"]));
        // In a table of texts too, if they can be names.
        assert_eq!(brief("name,place\nann,here\nbob,there\n").2, names(&["name", "place"]));
        assert_eq!(brief("ann,ann\nbob,there\n").2, names(&["?", "?"]));
        // A value that is missing or wrong is no name.
        assert_eq!(brief("0,n/a\n1,2\n2,3\n").2, names(&["?", "?"]));
        let one = of("a,b\n");
        assert_eq!((one.names, one.begin), (vec![None, None], 0));
    }

    #[test]
    fn units_can_be_below_the_names() {
        let look = of("time;speed;gear\ns;km/h;-\n0;1;2\n1;2;3\n");
        assert_eq!(look.units, [Some("s".to_owned()), Some("km/h".into()), None]);
        assert_eq!(look.names[1].as_deref(), Some("speed"));
        let text = "time,speed\nseconds since the start,of the wheels\n[s],[m/s]\n0,1\n1,2\n2,3\n";
        let look = of(text);
        assert_eq!(look.units, [Some("s".to_owned()), Some("m/s".into())]);
        assert_eq!(
            look.before,
            [("line 2".into(), "seconds since the start, of the wheels".into())]
        );
        assert!(text[look.begin..].starts_with("0,1"));
        // In a long table they are found by the same.
        let rows: String = (0..50).map(|i| format!("{i},{i}\n")).collect();
        assert_eq!(of(&format!("a,b\ns,V\n{rows}")).units[1].as_deref(), Some("V"));
        // The first row of values with a wrong one is none of them.
        let look = of(&format!("a,b\n0,error\n{rows}"));
        assert_eq!((look.units[1].as_deref(), look.begin), (None, 4));
    }

    #[test]
    fn what_is_before_the_table_is_kept() {
        let text = "Logger 5;;\nDate: 2024-01-31;;\nRate;100;\n\nt;v;w\n0;1;2\n1;2;3\n2;3;4\n\
                    3;4;5\n4;5;6\n5;6;7\n6;7;8\n7;8;9\n8;9;9\n9;9;9\n9;9;9\n";
        let look = of(text);
        assert_eq!(look.names[2].as_deref(), Some("w"));
        assert_eq!(look.named_in, Some(5));
        let kept: Vec<(&str, &str)> =
            look.before.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(kept, [("line 1", "Logger 5"), ("Date", "2024-01-31"), ("Rate", "100")]);
    }

    #[test]
    fn names_can_be_in_a_remark() {
        let look = of("# made by hand\n# t, v\n0,1\n1,2\n# later\n2,3\n");
        assert_eq!(look.names, [Some("t".to_owned()), Some("v".into())]);
        assert_eq!((look.remark, look.named_in), (Some(b'#'), Some(2)));
        assert_eq!(look.before, [("line 1".to_owned(), "made by hand".to_owned())]);
        // And in a line that is one cell shorter than the rows are.
        let look = of("t,v\n0,1,\n1,2,\n2,3,\n");
        assert_eq!(look.names, [Some("t".to_owned()), Some("v".into()), None]);
    }

    #[test]
    fn a_cell_can_have_several_lines() {
        let look = of("t,\"speed\n[km/h]\"\n0,1\n1,2\n2,3\n");
        assert!(look.splitter.multiline);
        assert_eq!(look.names[1].as_deref(), Some("speed [km/h]"));
        assert_eq!(look.begin, 17);
        // A quote that is none does not make one of the lines after it.
        assert!(!of("t,size\n0,\"5\n1,\"6\n2,\"7\n").splitter.multiline);
    }

    #[test]
    fn a_text_is_no_table_unless_it_is_called_one() {
        let prose = "This is a text, and a long one.\nIt has some commas, here and there, too.\n\
                     But not in each of its lines.\nIt ends here, after all.\n";
        let json = "{\n  \"a\": 1,\n  \"b\": 2,\n  \"c\": 3,\n  \"d\": 4\n}\n";
        let texts = "name,place\nann,here\nbob,there\n";
        for text in [prose, json, texts, "", "\n\n", "1\n2\n3\n"] {
            assert_eq!(look(text.as_bytes(), true, false), None, "{text}");
        }
        assert!(look(b"0,1\n1,2\n", true, false).is_some());
        assert!(look(b"0,1\n\0,2\n", true, true).is_none(), "no text has a zero");
        assert_eq!(brief("1\n2\n3\n").2, names(&["?"]));
        assert_eq!(brief("speed\n2\n3\n").2, names(&["speed"]));
    }

    #[test]
    fn the_end_of_a_part_is_not_taken_for_a_row() {
        let text = b"t,v,w\n0,1,2\n1,2,3\n2,3";
        let look = look(text, false, true).unwrap();
        assert_eq!((look.names.len(), look.begin), (3, 6));
    }
}
