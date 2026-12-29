//! Conversions from raw to physical values (MDF 4 CC block, MDF 3 CC block).

use std::sync::Arc;

use crate::expr::{self, Expr};

/// A conversion with its descriptive fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Conversion {
    pub name: String,
    pub unit: String,
    pub comment: String,
    pub phys_range: Option<(f64, f64)>,
    pub precision: Option<u8>,
    pub kind: ConversionKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConversionKind {
    Identity,
    /// phys = a·x + b
    Linear {
        a: f64,
        b: f64,
    },
    /// (P1·x² + P2·x + P3) / (P4·x² + P5·x + P6)
    Rational([f64; 6]),
    /// MDF 3 polynomial: (P2 − P4·(x − P5 − P6)) / (P3·(x − P5 − P6) − P1)
    Polynomial([f64; 6]),
    /// MDF 3 exponential and logarithmic conversions with seven parameters.
    Exponential([f64; 7]),
    Logarithmic([f64; 7]),
    /// An algebraic formula; the error when it cannot be parsed.
    Formula {
        text: String,
        expr: Result<Expr, String>,
    },
    /// Value to value with linear interpolation between the keys.
    TableInterp(Vec<(f64, f64)>),
    /// Value to value without interpolation: the value of the nearest key.
    Table(Vec<(f64, f64)>),
    /// Value range to value.
    RangeToValue {
        ranges: Vec<(f64, f64, f64)>,
        default: f64,
    },
    ValueToText {
        entries: Vec<(f64, Target)>,
        default: Target,
    },
    RangeToText {
        entries: Vec<(f64, f64, Target)>,
        default: Target,
    },
    TextToValue {
        entries: Vec<(String, f64)>,
        default: f64,
    },
    /// `None` output keeps the input text.
    TextToText {
        entries: Vec<(String, Option<String>)>,
        default: Option<String>,
    },
    /// MDF 4.2 bitfield text table: each mask's bits converted by their own table.
    Bitfield(Vec<(u64, Arc<Conversion>)>),
    /// Known but not applied (MDF 3 date and time); raw values pass through.
    Unsupported(String),
}

/// What a table entry maps to.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Text(String),
    Conversion(Arc<Conversion>),
    /// A nil link: the raw value is kept.
    Identity,
}

/// A physical value: a number or a text.
#[derive(Clone, Debug, PartialEq)]
pub enum Phys {
    Num(f64),
    Text(String),
}

impl Phys {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Phys::Num(v) => Some(*v),
            Phys::Text(_) => None,
        }
    }
}

/// Value-to-text mappings for display: `(lower, upper, text)`, equal bounds for single values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ValueTable {
    pub entries: Vec<(f64, f64, String)>,
    pub default: Option<String>,
}

impl Conversion {
    pub fn new(kind: ConversionKind) -> Conversion {
        Conversion {
            name: String::new(),
            unit: String::new(),
            comment: String::new(),
            phys_range: None,
            precision: None,
            kind,
        }
    }

    pub fn is_identity(&self) -> bool {
        match &self.kind {
            ConversionKind::Identity | ConversionKind::Unsupported(_) => true,
            ConversionKind::Linear { a, b } => *a == 1.0 && *b == 0.0,
            _ => false,
        }
    }

    /// Whether numeric input can give text output.
    pub fn has_text_output(&self) -> bool {
        use ConversionKind::*;
        matches!(
            &self.kind,
            ValueToText { .. } | RangeToText { .. } | TextToText { .. } | Bitfield(_)
        )
    }

    /// Whether the input is text (text to value, text to text).
    pub fn takes_text(&self) -> bool {
        matches!(self.kind, ConversionKind::TextToValue { .. } | ConversionKind::TextToText { .. })
    }

    /// Convert one raw number. `integer` tells range lookups whether the raw type is an integer:
    /// integer ranges include their upper bound, floating-point ranges do not.
    pub fn convert(&self, x: f64, integer: bool) -> Phys {
        self.convert_within(x, integer, false)
    }

    /// Convert a number that is a part of a bit field, or none. A bit field within another is not in
    /// the standard, and a few levels of them would take for ever: the part stays as it is.
    fn convert_within(&self, x: f64, integer: bool, in_field: bool) -> Phys {
        use ConversionKind::*;
        match &self.kind {
            Identity | Unsupported(_) => Phys::Num(x),
            Linear { a, b } => Phys::Num(a * x + b),
            Rational(p) => {
                Phys::Num((p[0] * x * x + p[1] * x + p[2]) / (p[3] * x * x + p[4] * x + p[5]))
            }
            Polynomial(p) => {
                let d = x - p[4] - p[5];
                Phys::Num((p[1] - p[3] * d) / (p[2] * d - p[0]))
            }
            Exponential(p) | Logarithmic(p) => {
                let f = if matches!(self.kind, Exponential(_)) { f64::exp } else { f64::ln };
                let v = if p[3] == 0.0 {
                    f(((x - p[6]) * p[5] - p[2]) / p[0]) / p[1]
                } else if p[0] == 0.0 {
                    f((p[2] / (x - p[6]) - p[5]) / p[3]) / p[4]
                } else {
                    f64::NAN
                };
                Phys::Num(v)
            }
            Formula { expr, .. } => Phys::Num(expr.as_ref().map(|e| e.eval(x)).unwrap_or(f64::NAN)),
            TableInterp(t) => Phys::Num(interpolate(t, x)),
            Table(t) => Phys::Num(nearest(t, x)),
            RangeToValue { ranges, default } => Phys::Num(
                ranges
                    .iter()
                    .find(|(lo, hi, _)| in_range(x, *lo, *hi, integer))
                    .map(|r| r.2)
                    .unwrap_or(*default),
            ),
            ValueToText { entries, default } => entries
                .iter()
                .find(|(k, _)| *k == x)
                .map(|(_, t)| t)
                .unwrap_or(default)
                .apply(x, integer, in_field),
            RangeToText { entries, default } => entries
                .iter()
                .find(|(lo, hi, _)| in_range(x, *lo, *hi, integer))
                .map(|(_, _, t)| t)
                .unwrap_or(default)
                .apply(x, integer, in_field),
            TextToValue { .. } | TextToText { .. } => Phys::Num(x),
            Bitfield(_) if in_field => Phys::Num(x),
            Bitfield(parts) => {
                if x.fract() != 0.0 || x < 0.0 {
                    return Phys::Text(String::new());
                }
                let v = x as u64;
                let mut out: Vec<String> = Vec::new();
                for (mask, conv) in parts {
                    let text = match conv.convert_within((v & mask) as f64, true, true) {
                        Phys::Text(t) => t,
                        Phys::Num(n) => format_num(n),
                    };
                    match (text.is_empty(), conv.name.is_empty()) {
                        (false, true) => out.push(text),
                        (false, false) => out.push(format!("{}={text}", conv.name)),
                        (true, false) => out.push(format!("{}=", conv.name)),
                        (true, true) => {}
                    }
                }
                Phys::Text(out.join("|"))
            }
        }
    }

    /// Convert one raw text (for text-to-value and text-to-text; other kinds keep it).
    pub fn convert_text(&self, s: &str) -> Phys {
        match &self.kind {
            ConversionKind::TextToValue { entries, default } => {
                Phys::Num(entries.iter().find(|(k, _)| k == s).map(|e| e.1).unwrap_or(*default))
            }
            ConversionKind::TextToText { entries, default } => {
                let out = match entries.iter().find(|(k, _)| k == s) {
                    Some((_, out)) => out.clone(),
                    None => default.clone(),
                };
                Phys::Text(out.unwrap_or_else(|| s.to_string()))
            }
            _ => Phys::Text(s.to_string()),
        }
    }

    /// Numbers for plotting: text results become NaN.
    pub fn numbers(&self, raw: &[f64], integer: bool) -> Vec<f64> {
        match &self.kind {
            ConversionKind::Identity | ConversionKind::Unsupported(_) => raw.to_vec(),
            ConversionKind::Linear { a, b } => raw.iter().map(|x| a * x + b).collect(),
            _ => {
                raw.iter().map(|&x| self.convert(x, integer).as_f64().unwrap_or(f64::NAN)).collect()
            }
        }
    }

    /// The text entries of value-to-text and range-to-text tables.
    pub fn value_table(&self) -> Option<ValueTable> {
        let text = |t: &Target| match t {
            Target::Text(s) => Some(s.clone()),
            _ => None,
        };
        match &self.kind {
            ConversionKind::ValueToText { entries, default } => Some(ValueTable {
                entries: entries.iter().filter_map(|(k, t)| Some((*k, *k, text(t)?))).collect(),
                default: text(default),
            }),
            ConversionKind::RangeToText { entries, default } => Some(ValueTable {
                entries: entries
                    .iter()
                    .filter_map(|(lo, hi, t)| Some((*lo, *hi, text(t)?)))
                    .collect(),
                default: text(default),
            }),
            _ => None,
        }
    }

    /// A one-line human description, e.g. `0.5·x − 3`.
    pub fn describe(&self) -> String {
        use ConversionKind::*;
        let p = |v: &[f64]| v.iter().map(|x| format_num(*x)).collect::<Vec<_>>().join(", ");
        match &self.kind {
            Identity => "identity".into(),
            Linear { a, b } => {
                if *b == 0.0 {
                    format!("{}·x", format_num(*a))
                } else if *b < 0.0 {
                    format!("{}·x − {}", format_num(*a), format_num(-b))
                } else {
                    format!("{}·x + {}", format_num(*a), format_num(*b))
                }
            }
            Rational(v) => format!(
                "rational ({}·x² + {}·x + {}) / ({}·x² + {}·x + {})",
                v[0], v[1], v[2], v[3], v[4], v[5]
            ),
            Polynomial(v) => format!("polynomial P = [{}]", p(v)),
            Exponential(v) => format!("exponential P = [{}]", p(v)),
            Logarithmic(v) => format!("logarithmic P = [{}]", p(v)),
            Formula { text, expr: Ok(_) } => format!("formula {text}"),
            Formula { text, expr: Err(e) } => format!("formula {text} (not understood: {e})"),
            TableInterp(t) => format!("table with interpolation, {} points", t.len()),
            Table(t) => format!("table without interpolation, {} points", t.len()),
            RangeToValue { ranges, .. } => format!("range to value, {} ranges", ranges.len()),
            ValueToText { entries, .. } => format!("value to text, {} entries", entries.len()),
            RangeToText { entries, .. } => format!("range to text, {} ranges", entries.len()),
            TextToValue { entries, .. } => format!("text to value, {} entries", entries.len()),
            TextToText { entries, .. } => format!("text to text, {} entries", entries.len()),
            Bitfield(parts) => format!("bitfield text table, {} masks", parts.len()),
            Unsupported(what) => format!("{what} (not applied)"),
        }
    }
}

impl Target {
    fn apply(&self, x: f64, integer: bool, in_field: bool) -> Phys {
        match self {
            Target::Text(s) => Phys::Text(s.clone()),
            Target::Conversion(c) => c.convert_within(x, integer, in_field),
            Target::Identity => Phys::Num(x),
        }
    }
}

/// Build a formula conversion.
pub fn formula(text: &str) -> ConversionKind {
    ConversionKind::Formula {
        text: text.to_string(),
        expr: expr::parse(text.trim().trim_end_matches('\0')).map_err(|e| e.to_string()),
    }
}

fn in_range(x: f64, lo: f64, hi: f64, integer: bool) -> bool {
    if integer {
        lo <= x && x <= hi
    } else {
        lo <= x && x < hi
    }
}

/// Linear interpolation, clamped to the first and last values outside the keys.
fn interpolate(t: &[(f64, f64)], x: f64) -> f64 {
    let (Some(first), Some(last)) = (t.first(), t.last()) else {
        return x;
    };
    if x.is_nan() {
        return f64::NAN;
    }
    if x <= first.0 {
        return first.1;
    }
    if x >= last.0 {
        return last.1;
    }
    // Keys that are no numbers have nothing before or after them.
    let i = t.partition_point(|(k, _)| *k <= x);
    let (Some(&(k0, v0)), Some(&(k1, v1))) = (t[..i].last(), t.get(i)) else {
        return f64::NAN;
    };
    if k1 == k0 {
        return v0;
    }
    v0 + (v1 - v0) * (x - k0) / (k1 - k0)
}

/// The value of the nearest key; halfway between two keys takes the lower one.
fn nearest(t: &[(f64, f64)], x: f64) -> f64 {
    if t.is_empty() {
        return x;
    }
    let hi = t.partition_point(|(k, _)| *k < x).min(t.len() - 1);
    let lo = hi.saturating_sub(1);
    if (x - t[hi].0).abs() >= (x - t[lo].0).abs() {
        t[lo].1
    } else {
        t[hi].1
    }
}

pub(crate) fn format_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ConversionKind::*;

    fn num(c: &ConversionKind, x: f64, int: bool) -> f64 {
        Conversion::new(c.clone()).convert(x, int).as_f64().unwrap()
    }

    #[test]
    fn numeric_kinds() {
        assert_eq!(num(&Linear { a: 0.5, b: -3.0 }, 4.0, true), -1.0);
        assert_eq!(num(&Rational([0.0, 2.0, 1.0, 0.0, 0.0, 4.0]), 3.0, true), 1.75);
        // MDF 3 polynomial with P2 = P3 = P5 = P6 = 0 is P4·x / P1.
        assert_eq!(num(&Polynomial([2.0, 0.0, 0.0, 6.0, 0.0, 0.0]), 3.0, true), 9.0);
        let e = [1.0, 2.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        assert!((num(&Exponential(e), 1.0, false) - 1f64.exp() / 2.0).abs() < 1e-15);
        assert!((num(&Logarithmic(e), 1.0, false) - 0.0).abs() < 1e-15);
        assert_eq!(num(&formula("X1 * 2 + 1"), 3.0, true), 7.0);
        assert!(num(&formula("nonsense("), 3.0, true).is_nan());
    }

    #[test]
    fn tables() {
        let t = vec![(0.0, 10.0), (10.0, 20.0), (15.0, -5.0)];
        let interp = TableInterp(t.clone());
        assert_eq!(num(&interp, -1.0, true), 10.0);
        assert_eq!(num(&interp, 5.0, true), 15.0);
        assert_eq!(num(&interp, 12.5, true), 7.5);
        assert_eq!(num(&interp, 99.0, true), -5.0);
        let near = Table(t);
        assert_eq!(num(&near, 4.0, true), 10.0);
        assert_eq!(num(&near, 5.0, true), 10.0, "halfway takes the lower key");
        assert_eq!(num(&near, 6.0, true), 20.0);
        assert_eq!(num(&near, 13.0, true), -5.0);
        assert_eq!(num(&near, 100.0, true), -5.0);
        assert_eq!(num(&near, -100.0, true), 10.0);
    }

    #[test]
    fn ranges_include_the_upper_bound_only_for_integers() {
        let r = RangeToValue { ranges: vec![(0.0, 4.0, 1.5), (5.0, 9.0, 2.5)], default: -1.0 };
        assert_eq!(num(&r, 0.0, true), 1.5);
        assert_eq!(num(&r, 4.0, true), 1.5);
        assert_eq!(num(&r, 4.0, false), -1.0);
        assert_eq!(num(&r, 4.5, false), -1.0);
        assert_eq!(num(&r, 9.0, true), 2.5);
        assert_eq!(num(&r, 10.0, true), -1.0);
    }

    #[test]
    fn texts_and_nested_conversions() {
        let c = Conversion::new(ValueToText {
            entries: vec![(3.0, Target::Text("three".into())), (4.0, Target::Identity)],
            default: Target::Conversion(Arc::new(Conversion::new(Linear { a: 10.0, b: 1.0 }))),
        });
        assert_eq!(c.convert(3.0, true), Phys::Text("three".into()));
        assert_eq!(c.convert(4.0, true), Phys::Num(4.0));
        assert_eq!(c.convert(2.0, true), Phys::Num(21.0));
        assert!(c.has_text_output());
        let vt = c.value_table().unwrap();
        assert_eq!(vt.entries, vec![(3.0, 3.0, "three".into())]);
        assert_eq!(vt.default, None);

        let tv = Conversion::new(TextToValue { entries: vec![("on".into(), 1.0)], default: -1.0 });
        assert_eq!(tv.convert_text("on"), Phys::Num(1.0));
        assert_eq!(tv.convert_text("off"), Phys::Num(-1.0));
        let tt = Conversion::new(TextToText {
            entries: vec![("a".into(), Some("A".into())), ("b".into(), None)],
            default: None,
        });
        assert_eq!(tt.convert_text("a"), Phys::Text("A".into()));
        assert_eq!(tt.convert_text("b"), Phys::Text("b".into()));
        assert_eq!(tt.convert_text("z"), Phys::Text("z".into()));
    }

    #[test]
    fn bitfields_join_their_parts() {
        let part = |name: &str, entries: Vec<(f64, &str)>| {
            let mut c = Conversion::new(ValueToText {
                entries: entries.into_iter().map(|(k, t)| (k, Target::Text(t.into()))).collect(),
                default: Target::Text(String::new()),
            });
            c.name = name.into();
            c
        };
        let c = Conversion::new(Bitfield(vec![
            (0b1, part("", vec![(1.0, "on")]).into()),
            (0b110, part("mode", vec![(2.0, "a"), (4.0, "b")]).into()),
        ]));
        assert_eq!(c.convert(5.0, true), Phys::Text("on|mode=b".into()));
        assert_eq!(c.convert(0.0, true), Phys::Text("mode=".into()));
        assert_eq!(c.convert(0.5, true), Phys::Text(String::new()));
    }
}
