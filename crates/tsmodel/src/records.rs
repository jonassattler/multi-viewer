//! Samples that are made of several values, such as those of a compound type of HDF5: fields that
//! have names, one within the other, and in arrays. The bytes are kept as they are in the file, and
//! a layout, which all samples of a series share, says what they are.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

/// What the bytes of a value are.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// How many there are.
    pub size: usize,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Number {
        of: Number,
        /// Whether the byte that counts most is the first.
        big: bool,
    },
    /// UTF-8, filled up with zeros.
    Text,
    /// Of no meaning that is known here.
    Bytes,
    Record(Vec<Field>),
    /// Of so many values along each dimension, those along the last one beside one another.
    Array(Vec<usize>, Box<Layout>),
    /// Held elsewhere in the file, and not read: what it is.
    Elsewhere(&'static str),
}

/// A number, of 1, 2, 4 or 8 bytes as integer, of 4 or 8 as floating point, and of two of those as
/// complex one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Number {
    Bool,
    Signed,
    Unsigned,
    Float,
    Complex,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    /// Where its bytes begin in those of what it is a field of.
    pub at: usize,
    pub of: Layout,
}

impl Layout {
    /// What numpy calls it, if it is one value: `<f8`, `|S5`.
    pub fn numpy(&self) -> Option<String> {
        let order = |big: bool| match (self.size, big) {
            (0..=1, _) => '|',
            (_, true) => '>',
            (_, false) => '<',
        };
        Some(match &self.kind {
            Kind::Number { of: Number::Bool, .. } => "|b1".into(),
            Kind::Number { of, big } => {
                let letter = match of {
                    Number::Signed => 'i',
                    Number::Unsigned => 'u',
                    Number::Complex => 'c',
                    _ => 'f',
                };
                format!("{}{letter}{}", order(*big), self.size)
            }
            Kind::Text => format!("|S{}", self.size),
            Kind::Bytes => format!("|V{}", self.size),
            Kind::Record(_) | Kind::Array(..) | Kind::Elsewhere(_) => return None,
        })
    }

    /// Write a value for a person.
    fn write(&self, bytes: &[u8], out: &mut String) {
        /// More values than this of an array are not written.
        const MOST: usize = 16;
        match &self.kind {
            Kind::Number { of, big } => out.push_str(&number(*of, bytes, *big)),
            Kind::Text => {
                let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                out.push_str(&format!("{:?}", String::from_utf8_lossy(&bytes[..end])));
            }
            Kind::Bytes => {
                let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
                out.push_str(&hex.join(" "));
            }
            Kind::Record(fields) => {
                out.push('{');
                for (i, field) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&field.name);
                    out.push_str(": ");
                    match bytes.get(field.at..field.at + field.of.size) {
                        Some(bytes) => field.of.write(bytes, out),
                        None => out.push('?'),
                    }
                }
                out.push('}');
            }
            Kind::Array(_, of) => {
                out.push('[');
                let all = bytes.chunks_exact(of.size.max(1));
                let more = all.len() > MOST;
                for (i, one) in all.take(MOST).enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    of.write(one, out);
                }
                out.push_str(if more { ", …]" } else { "]" });
            }
            Kind::Elsewhere(what) => out.push_str(&format!("({what})")),
        }
    }
}

/// What it is, as it is written of a type: `{a: {b: float64}, tag: text, x: int16[3]}`.
impl fmt::Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bits = 8 * self.size;
        match &self.kind {
            Kind::Number { of: Number::Bool, .. } => f.write_str("bool"),
            Kind::Number { of: Number::Signed, .. } => write!(f, "int{bits}"),
            Kind::Number { of: Number::Unsigned, .. } => write!(f, "uint{bits}"),
            Kind::Number { of: Number::Float, .. } => write!(f, "float{bits}"),
            Kind::Number { of: Number::Complex, .. } => write!(f, "complex{bits}"),
            Kind::Text => f.write_str("text"),
            Kind::Bytes => f.write_str("bytes"),
            Kind::Record(fields) => {
                f.write_str("{")?;
                for (i, field) in fields.iter().enumerate() {
                    write!(f, "{}{}: {}", if i > 0 { ", " } else { "" }, field.name, field.of)?;
                }
                f.write_str("}")
            }
            Kind::Array(sizes, of) => {
                let sizes: Vec<String> = sizes.iter().map(usize::to_string).collect();
                write!(f, "{of}[{}]", sizes.join(", "))
            }
            Kind::Elsewhere(what) => f.write_str(what),
        }
    }
}

fn number(of: Number, bytes: &[u8], big: bool) -> String {
    let bits = |bytes: &[u8]| {
        let add = |n: u64, b: &u8| n << 8 | u64::from(*b);
        if big {
            bytes.iter().fold(0, add)
        } else {
            bytes.iter().rev().fold(0, add)
        }
    };
    let float = |bytes: &[u8]| match bytes.len() {
        4 => f32::from_bits(bits(bytes) as u32).to_string(),
        _ => f64::from_bits(bits(bytes)).to_string(),
    };
    let unused = 64 - 8 * bytes.len().clamp(1, 8);
    match of {
        Number::Bool => (bits(bytes) != 0).to_string(),
        Number::Signed => ((bits(bytes) << unused) as i64 >> unused).to_string(),
        Number::Unsigned => bits(bytes).to_string(),
        Number::Float => float(bytes),
        Number::Complex => {
            let (re, im) = bytes.split_at(bytes.len() / 2);
            let im = float(im);
            let sign = if im.starts_with('-') { "" } else { "+" };
            format!("{}{sign}{im}i", float(re))
        }
    }
}

/// Records of one layout, back to back.
#[derive(Clone, Debug, PartialEq)]
pub struct Records {
    layout: Arc<Layout>,
    bytes: Vec<u8>,
}

impl Default for Records {
    /// None, of no fields: some of another layout can be added.
    fn default() -> Records {
        Records { layout: Arc::new(Layout { size: 0, kind: Kind::Record(vec![]) }), bytes: vec![] }
    }
}

impl Records {
    /// None if the bytes are no whole number of them.
    pub fn new(layout: Arc<Layout>, bytes: Vec<u8>) -> Option<Records> {
        let whole = match layout.size {
            0 => bytes.is_empty(),
            size => bytes.len().is_multiple_of(size),
        };
        whole.then_some(Records { layout, bytes })
    }

    pub fn layout(&self) -> &Arc<Layout> {
        &self.layout
    }

    /// Those of all of them.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn len(&self) -> usize {
        self.bytes.len().checked_div(self.layout.size).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn within(&self, range: Range<usize>) -> Range<usize> {
        range.start * self.layout.size..range.end * self.layout.size
    }

    pub fn get(&self, i: usize) -> &[u8] {
        &self.bytes[self.within(i..i + 1)]
    }

    pub fn slice(&self, start: usize, end: usize) -> Records {
        let bytes = self.bytes[self.within(start..end)].to_vec();
        Records { layout: self.layout.clone(), bytes }
    }

    pub fn pick(&self, which: &[usize]) -> Records {
        let bytes = which.iter().flat_map(|&i| self.get(i)).copied().collect();
        Records { layout: self.layout.clone(), bytes }
    }

    /// Whether some of the others can be put after these, or in their place.
    pub fn takes(&self, from: &Records) -> bool {
        self.layout == from.layout || self.is_empty()
    }

    /// Add some of others, which these take.
    pub fn append(&mut self, from: &Records, range: Range<usize>) {
        if self.is_empty() {
            self.layout = from.layout.clone();
        }
        self.bytes.extend_from_slice(&from.bytes[from.within(range)]);
    }

    /// Put some of others, which these take, in the place of those from `at` on.
    pub fn put(&mut self, at: usize, from: &Records, range: Range<usize>) {
        let to = self.within(at..at + range.len());
        self.bytes[to].copy_from_slice(&from.bytes[from.within(range)]);
    }

    pub fn byte_size(&self) -> usize {
        self.bytes.len()
    }

    /// Sample `i` written for a person: `{a: 1, b: {c: 2}}`.
    pub fn format(&self, i: usize) -> String {
        let mut out = String::new();
        self.layout.write(self.get(i), &mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number_of(size: usize, of: Number) -> Layout {
        Layout { size, kind: Kind::Number { of, big: false } }
    }

    fn field(name: &str, at: usize, of: Layout) -> Field {
        Field { name: name.into(), at, of }
    }

    /// `{a: {b: float64}, tag: text, x: int16[3]}`, a byte unused before `x`.
    fn layout() -> Arc<Layout> {
        let inner = Layout {
            size: 8,
            kind: Kind::Record(vec![field("b", 0, number_of(8, Number::Float))]),
        };
        let list = Kind::Array(vec![3], Box::new(number_of(2, Number::Signed)));
        let fields = vec![
            field("a", 0, inner),
            field("tag", 8, Layout { size: 3, kind: Kind::Text }),
            field("x", 12, Layout { size: 6, kind: list }),
        ];
        Arc::new(Layout { size: 18, kind: Kind::Record(fields) })
    }

    fn some(n: usize) -> Records {
        let mut bytes = Vec::new();
        for i in 0..n {
            bytes.extend((i as f64 + 0.5).to_le_bytes());
            bytes.extend(b"ok\0\0");
            (0..3).for_each(|k| bytes.extend((i as i16 - k).to_le_bytes()));
        }
        Records::new(layout(), bytes).unwrap()
    }

    #[test]
    fn records_are_written_with_their_fields() {
        let r = some(3);
        assert_eq!(r.len(), 3);
        assert_eq!(r.format(1), "{a: {b: 1.5}, tag: \"ok\", x: [1, 0, -1]}");
        assert_eq!(r.layout().to_string(), "{a: {b: float64}, tag: text, x: int16[3]}");
        assert!(Records::new(layout(), vec![0; 19]).is_none());
        assert_eq!((Records::default().len(), Records::default().is_empty()), (0, true));
    }

    #[test]
    fn some_of_them_are_taken_out_and_put_together() {
        let r = some(5);
        assert_eq!(r.slice(1, 3).format(0), r.format(1));
        assert_eq!(r.pick(&[4, 0]).format(0), r.format(4));
        let mut out = Records::default();
        assert!(out.takes(&r));
        out.append(&r, 1..3);
        out.append(&r, 0..1);
        assert_eq!((out.len(), out.format(2)), (3, r.format(0)));
        out.put(1, &r, 3..5);
        assert_eq!(out.format(2), r.format(4));
        let other = Arc::new(number_of(8, Number::Float));
        assert!(!out.takes(&Records::new(other, vec![0; 8]).unwrap()));
    }

    #[test]
    fn numbers_of_any_order_and_size_are_written() {
        assert_eq!(number(Number::Signed, &(-2i16).to_be_bytes(), true), "-2");
        assert_eq!(number(Number::Signed, &i64::MIN.to_le_bytes(), false), i64::MIN.to_string());
        assert_eq!(number(Number::Unsigned, &[200], false), "200");
        assert_eq!(number(Number::Float, &0.1f32.to_be_bytes(), true), "0.1");
        assert_eq!(number(Number::Bool, &[1], false), "true");
        let both: Vec<u8> = [1.5f64, -2.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(number(Number::Complex, &both, false), "1.5-2i");
        let names = [(8, Number::Float), (1, Number::Bool), (1, Number::Unsigned)];
        let names = names.map(|(size, of)| number_of(size, of).numpy().unwrap());
        assert_eq!(names, ["<f8", "|b1", "|u1"]);
    }
}
