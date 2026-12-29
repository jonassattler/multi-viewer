//! Server-sent events: how both APIs stream what a model says.

use std::io::{BufRead, Error, ErrorKind};

/// A line longer than this is no event, nor are lines that are together: something else answered.
const MOST: usize = 64 << 20;

/// The data of the next event, with its lines joined; None at the end. What a server sends only to
/// keep the connection open is an event without data here, so that whoever reads sees that it lives.
pub fn next(from: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut data: Option<String> = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = std::io::Read::take(&mut *from, MOST as u64).read_until(b'\n', &mut line)?;
        if read >= MOST {
            return Err(Error::new(ErrorKind::InvalidData, "a line without an end"));
        }
        // Its last event may have no empty line after it.
        if read == 0 {
            return Ok(data);
        }
        while matches!(line.last(), Some(b'\n' | b'\r')) {
            line.pop();
        }
        if line.is_empty() {
            match data {
                Some(data) => return Ok(Some(data)),
                None => continue,
            }
        }
        if line[0] == b':' {
            if data.is_none() {
                return Ok(Some(String::new()));
            }
            continue;
        }
        let text = String::from_utf8_lossy(&line);
        if let Some(rest) = text.strip_prefix("data:") {
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            if data.as_ref().map_or(0, String::len) + rest.len() >= MOST {
                return Err(Error::new(ErrorKind::InvalidData, "an event without an end"));
            }
            match &mut data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(rest);
                }
                None => data = Some(rest.to_owned()),
            }
        }
        // The name of an event is in its data as well, and nothing else is of use.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Vec<String> {
        let mut from = std::io::Cursor::new(text.as_bytes());
        std::iter::from_fn(|| next(&mut from).unwrap()).collect()
    }

    #[test]
    fn events_are_read_whatever_ends_their_lines() {
        assert_eq!(all("event: a\ndata: {1}\n\ndata: {2}\n\n"), ["{1}", "{2}"]);
        assert_eq!(all("event: a\r\ndata:{1}\r\n\r\n\r\ndata: {2}"), ["{1}", "{2}"]);
        assert_eq!(all("data: one\ndata: two\nid: 3\n\n"), ["one\ntwo"]);
        assert_eq!(all(": keep-alive\n\ndata: x\n\n"), ["", "x"]);
        assert_eq!(all(""), [""; 0]);
        assert_eq!(all("data: Größe\n\n"), ["Größe"]);
    }

    #[test]
    fn a_line_or_an_event_without_an_end_is_an_error() {
        use std::io::{BufReader, Read};
        struct Again(&'static [u8], usize);
        impl Read for Again {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                for b in buf.iter_mut() {
                    *b = self.0[self.1 % self.0.len()];
                    self.1 += 1;
                }
                Ok(buf.len())
            }
        }
        let more = "data: more and more and more and more and more\n".as_bytes();
        for part in [&b"x"[..], more] {
            // It ends in the test, or a mistake would take all the memory there is.
            let mut from = BufReader::new(Again(part, 0).take(2 * MOST as u64));
            assert!(next(&mut from).is_err());
        }
    }
}
