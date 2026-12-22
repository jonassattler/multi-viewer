//! Where the rows of a text table are, and the cells in them.

use std::ops::Range;

/// What the rows of a text are told apart by, and the cells of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Splitter {
    pub delimiter: u8,
    /// What ends a line: \n, or the \r of old programs.
    pub newline: u8,
    /// Whether a cell in quotes can go on in the next line.
    pub multiline: bool,
}

/// No cell in quotes is longer than this. A quote that is not closed by then is one of the text.
const CELL_MOST: usize = 1 << 20;

/// Where a row ends.
pub struct End {
    /// Where the next one begins.
    pub next: usize,
    /// It has a quote that is not closed in it, so that it may go on in the next line.
    pub open: bool,
}

impl Splitter {
    /// The cells of the row that begins at `at`, up to the one with the index `last`: those after
    /// it are only gone past.
    pub fn row(&self, text: &[u8], at: usize, last: usize, cells: &mut Vec<Range<usize>>) -> End {
        cells.clear();
        let (mut at, mut open) = (at, false);
        loop {
            let begin = at;
            let mut from = at;
            while from < text.len() && text[from] == b' ' {
                from += 1;
            }
            if text.get(from) == Some(&b'"') {
                match self.closed(text, from + 1) {
                    Some(after) => at = after,
                    None => open = true,
                }
            }
            let ends = |b: &u8| *b == self.delimiter || *b == self.newline;
            at = text[at..].iter().position(ends).map_or(text.len(), |n| at + n);
            if cells.len() <= last {
                cells.push(begin..at);
            }
            if at == text.len() || text[at] == self.newline {
                return End { next: (at + 1).min(text.len()), open };
            }
            at += 1;
            // Nothing in quotes is left to be mistaken for the end of the line.
            if cells.len() > last && !self.multiline {
                let end = |b: &u8| *b == self.newline;
                let next = text[at..].iter().position(end).map_or(text.len(), |n| at + n + 1);
                return End { next, open };
            }
        }
    }

    /// After the quote that closes the one before `at`; two of them are one in the text. One in
    /// another line does only if the cell ends with it: else both of them were letters.
    fn closed(&self, text: &[u8], mut at: usize) -> Option<usize> {
        let most = text.len().min(at + CELL_MOST);
        let mut further = false;
        while at < most {
            match text[at] {
                b'"' if text.get(at + 1) == Some(&b'"') => at += 2,
                b'"' => return (!further || self.ends(text, at + 1)).then_some(at + 1),
                b if b == self.newline => {
                    if !self.multiline {
                        return None;
                    }
                    further = true;
                    at += 1;
                }
                _ => at += 1,
            }
        }
        None
    }

    /// Whether there is nothing but spaces from `at` to the end of the cell.
    fn ends(&self, text: &[u8], at: usize) -> bool {
        let next = text[at..].iter().find(|b| !matches!(b, b' ' | b'\r') || **b == self.newline);
        next.is_none_or(|b| *b == self.delimiter || *b == self.newline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(splitter: Splitter, text: &str, last: usize) -> Vec<Vec<&str>> {
        let (mut at, mut out, mut cells) = (0, Vec::new(), Vec::new());
        while at < text.len() {
            at = splitter.row(text.as_bytes(), at, last, &mut cells).next;
            out.push(cells.iter().map(|c| &text[c.clone()]).collect());
        }
        out
    }

    const PLAIN: Splitter = Splitter { delimiter: b',', newline: b'\n', multiline: false };

    #[test]
    fn rows_and_their_cells() {
        assert_eq!(all(PLAIN, "a,b\n1,2", 9), [vec!["a", "b"], vec!["1", "2"]]);
        assert_eq!(all(PLAIN, ",\n\n1,\n", 9), [vec!["", ""], vec![""], vec!["1", ""]]);
        assert_eq!(all(PLAIN, "a,b,c\n1,2,3\n", 0), [["a"], ["1"]]);
        let tabs = Splitter { delimiter: b'\t', ..PLAIN };
        assert_eq!(all(tabs, "a\t\tc\r\n", 9), [["a", "", "c\r"]]);
    }

    #[test]
    fn a_delimiter_in_quotes_is_none() {
        let text = "\"a,b\", \"c \"\"d,\"\"\",e\"f,g\n";
        assert_eq!(all(PLAIN, text, 9), [["\"a,b\"", " \"c \"\"d,\"\"\"", "e\"f", "g"]]);
        // One that is not closed is a letter as any other, and is told of.
        let mut cells = Vec::new();
        let end = PLAIN.row(b"\"a,b\nc,d\"\n", 0, 9, &mut cells);
        assert!(end.open && end.next == 5 && cells == [0..2, 3..4]);
    }

    #[test]
    fn a_cell_in_quotes_can_be_of_several_lines() {
        let many = Splitter { multiline: true, ..PLAIN };
        assert_eq!(all(many, "\"a\nb\",c\n1,2\n", 9), [["\"a\nb\"", "c"], ["1", "2"]]);
        // Also when only what is before it is asked for.
        assert_eq!(all(many, "0,\"a\nb\"\n1,2\n", 0), [["0"], ["1"]]);
        assert_eq!(all(many, "\"a\nb\n", 9), [["\"a"], ["b"]], "never closed");
    }
}
