//! Units as written in measurement files, mapped to UCUM (case-sensitive "c/s" codes).
//!
//! Files spell units however their tool liked: `°C`, `degC`, `km/h`, `kph`, `U/min`, `rpm`,
//! `m/s²`, `Nm`. Some of those spellings are *valid but wrong* UCUM: `mph` parses as
//! milli-phot, `kph` as kilo-phot, `U/min` as enzyme units per minute. So the order is:
//!
//! 1. a table of known engineering spellings (checked first, so the traps above lose),
//! 2. the string itself, if it already is valid UCUM,
//! 3. a syntactic clean-up (`²`→`2`, `^`, `µ`→`u`, `·`/`*`/space→`.`, word tokens such as
//!    `sec` or `Nm`) followed by validation,
//! 4. otherwise a UCUM annotation `{…}`, which is valid UCUM that says "unit unknown".
//!
//! The raw text is always kept; nothing here converts values.

use std::fmt;

/// How a raw unit string became its UCUM code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UcumStatus {
    /// The file gave no unit.
    None,
    /// The raw text already was valid UCUM.
    Exact,
    /// Rewritten from a known spelling to valid UCUM.
    Mapped,
    /// Not understood; wrapped as a UCUM annotation `{raw}`.
    Annotated,
    /// Not understood and cannot even be an annotation (non-ASCII text).
    Unknown,
}

/// A unit as the file wrote it, and as UCUM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub raw: Option<String>,
    pub ucum: Option<String>,
    pub status: UcumStatus,
}

impl Default for Unit {
    fn default() -> Self {
        Unit::none()
    }
}

impl Unit {
    pub fn none() -> Unit {
        Unit { raw: None, ucum: None, status: UcumStatus::None }
    }

    /// Map a raw unit; empty text means no unit.
    pub fn from_raw(raw: &str) -> Unit {
        let trimmed = raw.trim().trim_matches('\0').trim();
        if trimmed.is_empty() {
            return Unit::none();
        }
        let (ucum, status) = to_ucum(trimmed);
        Unit { raw: Some(trimmed.to_owned()), ucum, status }
    }

    pub fn from_option(raw: Option<&str>) -> Unit {
        raw.map_or_else(Unit::none, Unit::from_raw)
    }

    /// The text to show beside a value: the raw unit as the file wrote it.
    pub fn label(&self) -> &str {
        self.raw.as_deref().or(self.ucum.as_deref()).unwrap_or("")
    }

    pub fn is_none(&self) -> bool {
        self.status == UcumStatus::None
    }

    /// Whether it is a unit that is understood, rather than some word.
    pub fn is_known(&self) -> bool {
        matches!(self.status, UcumStatus::Exact | UcumStatus::Mapped)
    }
}

impl fmt::Display for Unit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// A text longer than this is no unit, whatever is in it.
const LONGEST: usize = 256;

/// Map raw unit text to a UCUM code. Never fails: unknown units are annotated.
pub fn to_ucum(raw: &str) -> (Option<String>, UcumStatus) {
    let t = raw.trim();
    if t.is_empty() {
        return (None, UcumStatus::None);
    }
    if t.len() > LONGEST {
        return (None, UcumStatus::Unknown);
    }
    // A unit in brackets, "[km/h]" or "(rpm)", unless the brackets are UCUM's own ("[psi]").
    let inner = strip_wrapping(t);
    let candidates: &[&str] = if inner == t { &[t] } else { &[t, inner] };
    for &cand in candidates {
        if let Some(code) = lookup_exact(cand) {
            return (Some(code.to_owned()), UcumStatus::Mapped);
        }
        if is_valid(cand) {
            let status = if cand == t { UcumStatus::Exact } else { UcumStatus::Mapped };
            return (Some(cand.to_owned()), status);
        }
        if let Some(code) = lookup_caseless(cand) {
            return (Some(code.to_owned()), UcumStatus::Mapped);
        }
    }
    let cleaned = clean(inner);
    if let Some(code) = lookup_exact(&cleaned).or_else(|| lookup_caseless(&cleaned)) {
        return (Some(code.to_owned()), UcumStatus::Mapped);
    }
    if is_valid(&cleaned) {
        return (Some(cleaned), UcumStatus::Mapped);
    }
    if inner.is_ascii() && !inner.contains(['{', '}']) {
        let annotated: String =
            inner.chars().map(|c| if c.is_ascii_whitespace() { '_' } else { c }).collect();
        return (Some(format!("{{{annotated}}}")), UcumStatus::Annotated);
    }
    (None, UcumStatus::Unknown)
}

fn strip_wrapping(t: &str) -> &str {
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some(inner) = t.strip_prefix(open).and_then(|s| s.strip_suffix(close)) {
            if !inner.contains([open, close]) && !is_valid(t) {
                return inner.trim();
            }
        }
    }
    t
}

/// Whole-string spellings matched case-sensitively, checked *before* validity: the traps
/// that are valid UCUM but mean something else in a measurement file live here.
fn lookup_exact(t: &str) -> Option<&'static str> {
    const EXACT: &[(&str, &str)] = &[
        ("mph", "[mi_i]/h"),
        ("MPH", "[mi_i]/h"),
        ("kph", "km/h"),
        ("KPH", "km/h"),
        ("ft", "[ft_i]"),
        ("mb", "mbar"),
        ("Grad", "deg"),
        ("Nm", "N.m"),
        ("kNm", "kN.m"),
        ("PS", "{PS}"),
        ("MWh", "MW.h"),
        ("mWh", "mW.h"),
        ("-", "1"),
        ("--", "1"),
        ("°C", "Cel"),
        ("℃", "Cel"),
        ("° C", "Cel"),
        ("°F", "[degF]"),
        ("℉", "[degF]"),
        ("°", "deg"),
        ("°/s", "deg/s"),
        ("°/s²", "deg/s2"),
        ("U/min", "{rev}/min"),
        ("U/s", "{rev}/s"),
        ("1/min", "/min"),
        ("1/s", "/s"),
        ("1/h", "/h"),
        ("Ω", "Ohm"),
        ("kΩ", "kOhm"),
        ("MΩ", "MOhm"),
        ("mΩ", "mOhm"),
        ("‰", "[ppth]"),
        ("µs", "us"),
        ("μs", "us"),
        ("G", "[g]"),
    ];
    EXACT.iter().find(|(k, _)| *k == t).map(|(_, code)| *code)
}

/// Whole-string spellings matched ignoring case, checked *after* validity so that a valid
/// unit ("MOhm", "nm", "kN") never reaches them.
fn lookup_caseless(t: &str) -> Option<&'static str> {
    const CASELESS: &[(&str, &str)] = &[
        ("none", "1"),
        ("[-]", "1"),
        ("n/a", "1"),
        ("dimensionless", "1"),
        ("rpm", "{rev}/min"),
        ("r/min", "{rev}/min"),
        ("rev/min", "{rev}/min"),
        ("1/min", "/min"),
        ("rps", "{rev}/s"),
        ("mph", "[mi_i]/h"),
        ("kph", "km/h"),
        ("kmh", "km/h"),
        ("km/hr", "km/h"),
        ("kmph", "km/h"),
        ("km/std", "km/h"),
        ("m/sec", "m/s"),
        ("m/s^2", "m/s2"),
        ("m/s²", "m/s2"),
        ("m/sec^2", "m/s2"),
        ("m/sec²", "m/s2"),
        ("mps2", "m/s2"),
        ("degc", "Cel"),
        ("deg c", "Cel"),
        ("deg_c", "Cel"),
        ("celsius", "Cel"),
        ("grad c", "Cel"),
        ("gradc", "Cel"),
        ("degf", "[degF]"),
        ("fahrenheit", "[degF]"),
        ("kelvin", "K"),
        ("grad", "deg"),
        ("degree", "deg"),
        ("degrees", "deg"),
        ("rad/sec", "rad/s"),
        ("nm", "N.m"),
        ("n.m", "N.m"),
        ("n*m", "N.m"),
        ("n-m", "N.m"),
        ("knm", "kN.m"),
        ("lbf*ft", "[lbf_av].[ft_i]"),
        ("ft*lbf", "[ft_i].[lbf_av]"),
        ("lbft", "[lbf_av].[ft_i]"),
        ("ft-lb", "[ft_i].[lbf_av]"),
        ("psi", "[psi]"),
        ("psig", "[psi]{gauge}"),
        ("psia", "[psi]{absolute}"),
        ("ksi", "10*3.[psi]"),
        ("mmhg", "mm[Hg]"),
        ("inhg", "[in_i'Hg]"),
        ("mh2o", "m[H2O]"),
        ("mmh2o", "mm[H2O]"),
        ("atm", "atm"),
        ("ppm", "[ppm]"),
        ("ppb", "[ppb]"),
        ("ppt", "[pptr]"),
        ("pct", "%"),
        ("percent", "%"),
        ("sec", "s"),
        ("secs", "s"),
        ("second", "s"),
        ("seconds", "s"),
        ("msec", "ms"),
        ("usec", "us"),
        ("nsec", "ns"),
        ("hr", "h"),
        ("hrs", "h"),
        ("hour", "h"),
        ("hours", "h"),
        ("std", "h"),
        ("mins", "min"),
        ("minute", "min"),
        ("minutes", "min"),
        ("day", "d"),
        ("days", "d"),
        ("wh", "W.h"),
        ("kwh", "kW.h"),
        ("ah", "A.h"),
        ("mah", "mA.h"),
        ("kva", "kV.A"),
        ("va", "V.A"),
        ("var", "{var}"),
        ("ohm", "Ohm"),
        ("ohms", "Ohm"),
        ("kohm", "kOhm"),
        ("mohm", "mOhm"),
        ("inch", "[in_i]"),
        ("inches", "[in_i]"),
        ("in", "[in_i]"),
        ("ft", "[ft_i]"),
        ("feet", "[ft_i]"),
        ("yd", "[yd_i]"),
        ("mi", "[mi_i]"),
        ("mile", "[mi_i]"),
        ("miles", "[mi_i]"),
        ("nmi", "[nmi_i]"),
        ("kn", "[kn_i]"),
        ("knot", "[kn_i]"),
        ("knots", "[kn_i]"),
        ("kt", "[kn_i]"),
        ("lb", "[lb_av]"),
        ("lbs", "[lb_av]"),
        ("lbm", "[lb_av]"),
        ("oz", "[oz_av]"),
        ("lbf", "[lbf_av]"),
        ("gal", "[gal_us]"),
        ("gph", "[gal_us]/h"),
        ("mpg", "[mi_i]/[gal_us]"),
        ("l/100km", "L/(100.km)"),
        ("ft/s", "[ft_i]/s"),
        ("fps", "[ft_i]/s"),
        ("in/s", "[in_i]/s"),
        ("g-force", "[g]"),
        ("gforce", "[g]"),
        ("gee", "[g]"),
        ("db", "dB"),
        ("dba", "dB{A}"),
        ("db(a)", "dB{A}"),
        ("lux", "lx"),
        ("hp", "{hp}"),
        ("bit", "bit"),
        ("byte", "By"),
        ("bytes", "By"),
        ("bps", "bit/s"),
        ("kbps", "kbit/s"),
        ("mbps", "Mbit/s"),
        ("counts", "{count}"),
        ("count", "{count}"),
        ("cnt", "{count}"),
        ("steps", "{step}"),
        ("inc", "{inc}"),
        ("digits", "{digit}"),
        ("ue", "um/m"),
        ("µe", "um/m"),
        ("μe", "um/m"),
        ("µm/m", "um/m"),
        ("μm/m", "um/m"),
        ("microstrain", "um/m"),
        ("µstrain", "um/m"),
        ("strain", "m/m"),
    ];
    let lower = t.to_lowercase();
    CASELESS.iter().find(|(k, _)| *k == lower).map(|(_, code)| *code)
}

/// Per-token spellings used after splitting on `.` and `/`.
fn lookup_token(token: &str) -> Option<&'static str> {
    const TOKENS: &[(&str, &str)] = &[
        ("sec", "s"),
        ("secs", "s"),
        ("hr", "h"),
        ("hrs", "h"),
        ("Nm", "N.m"),
        ("Wh", "W.h"),
        ("kWh", "kW.h"),
        ("Ah", "A.h"),
        ("mAh", "mA.h"),
        ("rpm", "{rev}/min"),
        ("psi", "[psi]"),
        ("ppm", "[ppm]"),
        ("ohm", "Ohm"),
        ("ohms", "Ohm"),
        ("inch", "[in_i]"),
        ("ft", "[ft_i]"),
        ("lb", "[lb_av]"),
        ("lbf", "[lbf_av]"),
        ("degC", "Cel"),
        ("degF", "[degF]"),
        ("Grad", "deg"),
        ("grad", "deg"),
        ("°C", "Cel"),
        ("°F", "[degF]"),
        ("°", "deg"),
        ("°K", "K"),
        ("Ω", "Ohm"),
        ("kΩ", "kOhm"),
        ("mΩ", "mOhm"),
        ("‰", "[ppth]"),
        ("mph", "[mi_i]/h"),
        ("kph", "km/h"),
    ];
    // The names of units, which no other spelling differs from only by its capitals.
    const NAMES: &[(&str, &str)] = &[("newton", "N"), ("newtons", "N")];
    let name = || NAMES.iter().find(|(k, _)| k.eq_ignore_ascii_case(token));
    TOKENS.iter().find(|(k, _)| *k == token).or_else(name).map(|(_, code)| *code)
}

/// Syntactic clean-up toward UCUM: superscripts, `^`, micro signs, product signs, word
/// tokens. The result may still be invalid; the caller validates.
fn clean(t: &str) -> String {
    let mut s = String::with_capacity(t.len());
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            'µ' | 'μ' => s.push('u'),
            '²' => s.push('2'),
            '³' => s.push('3'),
            '¹' => s.push('1'),
            '⁴' => s.push('4'),
            '⁻' => s.push('-'),
            '^' => {}
            '·' | '⋅' | '×' | '*' | '∙' => s.push('.'),
            ' ' | '\t' => {
                // "N m" is a product; "1 / s" is spacing around an operator.
                let prev = s.chars().last();
                let next = chars.peek().copied();
                let op = |c: Option<char>| matches!(c, Some('/' | '.' | '(' | ')') | None);
                if !op(prev) && !op(next) && !matches!(next, Some(' ' | '\t')) {
                    s.push('.');
                }
            }
            _ => s.push(c),
        }
    }
    // Token-wise words: split on '.', '/', '(' and ')', keeping the separators.
    let mut out = String::with_capacity(s.len());
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        if token.is_empty() {
            return;
        }
        // Keep a trailing exponent ("sec2") attached to the mapped token.
        let split = token
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_ascii_digit() || *c == '-' || *c == '+')
            .last()
            .map_or(token.len(), |(i, _)| i);
        let (word, exp) = token.split_at(split);
        match lookup_token(word) {
            Some(code) if !exp.is_empty() && code.contains(['.', '/']) => {
                out.push('(');
                out.push_str(code);
                out.push(')');
                out.push_str(exp);
            }
            Some(code) => {
                out.push_str(code);
                out.push_str(exp);
            }
            None => out.push_str(token),
        }
        token.clear();
    };
    for c in s.chars() {
        if matches!(c, '.' | '/' | '(' | ')') {
            flush(&mut token, &mut out);
            out.push(c);
        } else {
            token.push(c);
        }
    }
    flush(&mut token, &mut out);
    // UCUM has no parenthesised exponent: "(N.m)2" is invalid, but the common case of a
    // mapped product without exponent, "(N.m)", is fine.
    out
}

// --- validation -------------------------------------------------------------------------

const PREFIXES: &[&str] = &[
    "da", "Ki", "Mi", "Gi", "Ti", "Y", "Z", "E", "P", "T", "G", "M", "k", "h", "d", "c", "m", "u",
    "n", "p", "f", "a", "z", "y",
];

/// Atoms that accept a prefix.
const METRIC: &[&str] = &[
    "m",
    "s",
    "g",
    "rad",
    "K",
    "C",
    "cd",
    "mol",
    "sr",
    "Hz",
    "N",
    "Pa",
    "J",
    "W",
    "A",
    "V",
    "F",
    "Ohm",
    "S",
    "Wb",
    "Cel",
    "T",
    "H",
    "lm",
    "lx",
    "Bq",
    "Gy",
    "Sv",
    "l",
    "L",
    "ar",
    "t",
    "bar",
    "u",
    "eV",
    "pc",
    "[c]",
    "[h]",
    "[k]",
    "[eps_0]",
    "[mu_0]",
    "[e]",
    "[m_e]",
    "[m_p]",
    "[G]",
    "[g]",
    "[ly]",
    "gf",
    "Ky",
    "Gal",
    "dyn",
    "erg",
    "P",
    "St",
    "Mx",
    "G",
    "Oe",
    "Gb",
    "sb",
    "Lmb",
    "ph",
    "Ci",
    "R",
    "RAD",
    "REM",
    "cal",
    "cal_[15]",
    "cal_[20]",
    "cal_m",
    "cal_IT",
    "cal_th",
    "[Cal]",
    "B",
    "B[SPL]",
    "B[V]",
    "B[mV]",
    "B[uV]",
    "B[10.nV]",
    "B[W]",
    "B[kW]",
    "Np",
    "mho",
    "bit",
    "By",
    "Bd",
    "kat",
    "U",
    "[iU]",
    "[IU]",
    "eq",
    "osm",
    "g%",
    "m[Hg]",
    "m[H2O]",
    "atm",
    "tex",
    "st",
    "b",
    "[CCID_50]",
];

/// Atoms that do not accept a prefix.
const NON_METRIC: &[&str] = &[
    "10*",
    "10^",
    "[pi]",
    "%",
    "[ppth]",
    "[ppm]",
    "[ppb]",
    "[pptr]",
    "gon",
    "deg",
    "'",
    "''",
    "min",
    "h",
    "d",
    "a_t",
    "a_j",
    "a_g",
    "a",
    "wk",
    "mo_s",
    "mo_j",
    "mo_g",
    "mo",
    "[degF]",
    "[degR]",
    "[degRe]",
    "[psi]",
    "[in_i]",
    "[ft_i]",
    "[yd_i]",
    "[mi_i]",
    "[fth_i]",
    "[nmi_i]",
    "[kn_i]",
    "[sin_i]",
    "[sft_i]",
    "[syd_i]",
    "[cin_i]",
    "[cft_i]",
    "[cyd_i]",
    "[bf_i]",
    "[cr_i]",
    "[mil_i]",
    "[cml_i]",
    "[hd_i]",
    "[in_us]",
    "[ft_us]",
    "[mi_us]",
    "[gal_us]",
    "[bbl_us]",
    "[qt_us]",
    "[pt_us]",
    "[gil_us]",
    "[foz_us]",
    "[fdr_us]",
    "[min_us]",
    "[crd_us]",
    "[bu_us]",
    "[gal_wi]",
    "[pk_us]",
    "[dqt_us]",
    "[dpt_us]",
    "[tbs_us]",
    "[tsp_us]",
    "[cup_us]",
    "[gal_br]",
    "[pk_br]",
    "[bu_br]",
    "[qt_br]",
    "[pt_br]",
    "[gil_br]",
    "[foz_br]",
    "[fdr_br]",
    "[min_br]",
    "[gr]",
    "[lb_av]",
    "[oz_av]",
    "[dr_av]",
    "[scwt_av]",
    "[lcwt_av]",
    "[ston_av]",
    "[lton_av]",
    "[stone_av]",
    "[lbf_av]",
    "[in_i'Hg]",
    "[in_i'H2O]",
    "[car_m]",
    "[car_Au]",
    "Ao",
    "att",
    "circ",
    "sph",
    "[diop]",
    "[p'diop]",
    "%[slope]",
    "[mesh_i]",
    "[Ch]",
    "[drp]",
    "[hnsf'U]",
    "[MET]",
    "[hp'_X]",
    "[hp'_C]",
    "[kp_C]",
    "[todd'U]",
    "[lne]",
    "[pnt]",
    "[pca]",
    "[den]",
    "[CFU]",
    "[pH]",
];

fn is_atom(sym: &str) -> bool {
    if METRIC.contains(&sym) || NON_METRIC.contains(&sym) {
        return true;
    }
    PREFIXES.iter().any(|p| sym.strip_prefix(p).is_some_and(|rest| METRIC.contains(&rest)))
}

/// Whether `s` is a syntactically valid UCUM expression over the known atoms.
pub fn is_valid(s: &str) -> bool {
    let mut p = Parser { s: s.as_bytes(), i: 0 };
    // A leading '/' is a reciprocal ("/min"); the rest parses the same.
    p.eat(b'/');
    let ok = p.term();
    ok && p.i == p.s.len()
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn term(&mut self) -> bool {
        if !self.component() {
            return false;
        }
        while matches!(self.peek(), Some(b'.' | b'/')) {
            self.i += 1;
            if !self.component() {
                return false;
            }
        }
        true
    }

    fn component(&mut self) -> bool {
        match self.peek() {
            None => false,
            Some(b'(') => {
                self.i += 1;
                self.term() && self.eat(b')')
            }
            Some(b'{') => self.annotation(),
            Some(c) if c.is_ascii_digit() && !self.at_ten_star() => {
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.i += 1;
                }
                // A factor may carry an annotation ("10{cells}") but nothing else.
                if self.peek() == Some(b'{') {
                    return self.annotation();
                }
                true
            }
            Some(_) => {
                if !self.simple_unit() {
                    return false;
                }
                self.exponent();
                if self.peek() == Some(b'{') {
                    return self.annotation();
                }
                true
            }
        }
    }

    fn at_ten_star(&self) -> bool {
        self.s[self.i..].starts_with(b"10*") || self.s[self.i..].starts_with(b"10^")
    }

    fn annotation(&mut self) -> bool {
        if !self.eat(b'{') {
            return false;
        }
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                b'}' => return true,
                b'{' => return false,
                33..=126 => {}
                _ => return false,
            }
        }
        false
    }

    fn exponent(&mut self) {
        let start = self.i;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.i += 1;
        }
        if self.peek().is_some_and(|c| c.is_ascii_digit()) {
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
            }
        } else {
            self.i = start;
        }
    }

    /// The symbol up to the next operator, digit, sign or annotation, brackets taken whole.
    fn simple_unit(&mut self) -> bool {
        let start = self.i;
        if self.at_ten_star() {
            self.i += 3;
            return true;
        }
        let mut depth = 0;
        while let Some(c) = self.peek() {
            match c {
                b'[' => depth += 1,
                b']' => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                _ if depth > 0 => {}
                b'.' | b'/' | b'(' | b')' | b'{' | b'}' | b'+' | b'-' => break,
                c if c.is_ascii_digit() => {
                    // Digits end the symbol unless the symbol continues after them with a
                    // bracket ("m[H2O]" never gets here; "cal_[15]" does through '[').
                    break;
                }
                c if !(33..=126).contains(&c) => return false,
                _ => {}
            }
            self.i += 1;
        }
        if depth != 0 || self.i == start {
            return false;
        }
        let sym = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
        is_atom(sym)
    }
}

// --- analysis ---------------------------------------------------------------------------

/// One symbol of a valid UCUM expression: the atom, kept whole when it is a bracketed or
/// annotated symbol and stripped of its metric prefix otherwise, that prefix when it had
/// one ("k" in "km"), and the exponent it carries, signed by the divisions around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Atom {
    pub atom: String,
    pub prefix: Option<String>,
    pub exponent: i32,
}

/// Walk a valid UCUM expression and list the atoms it is built from with the exponents they
/// carry: parentheses folded in, and in `a/b.c` the division reaches everything after it, so
/// all three come out as they are written. Pure factors -- bare numbers, `10*`, annotations
/// attached to a symbol -- carry nothing and are left out; an annotation standing on its own
/// (`{rev}`) is an atom. None if the text does not parse.
pub fn analyse(code: &str) -> Option<Vec<Atom>> {
    let mut a = Analyser { s: code.as_bytes(), i: 0, out: Vec::new() };
    // A leading '/' inverts the whole term ("/min").
    let sign = if a.eat(b'/') { -1 } else { 1 };
    if !a.term(sign) || a.i != a.s.len() {
        return None;
    }
    Some(a.out)
}

/// Split a metric prefix off a symbol, the way [`is_atom`] accepts one. Bracketed symbols
/// and annotations never carry one, and a symbol that is an atom itself keeps its spelling:
/// "T" is tesla, not a prefixed nothing, and "min" is the minute, not milli-inches.
fn split_prefix(sym: &str) -> (Option<String>, &str) {
    if METRIC.contains(&sym) || NON_METRIC.contains(&sym) || sym.starts_with(['[', '{']) {
        return (None, sym);
    }
    for p in PREFIXES {
        if let Some(rest) = sym.strip_prefix(p) {
            if METRIC.contains(&rest) {
                return (Some((*p).to_owned()), rest);
            }
        }
    }
    (None, sym)
}

struct Analyser<'a> {
    s: &'a [u8],
    i: usize,
    out: Vec<Atom>,
}

impl<'a> Analyser<'a> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn at_ten_star(&self) -> bool {
        self.s[self.i..].starts_with(b"10*") || self.s[self.i..].starts_with(b"10^")
    }

    fn term(&mut self, sign: i32) -> bool {
        let mut sign = sign;
        if !self.component(sign) {
            return false;
        }
        while matches!(self.peek(), Some(b'.' | b'/')) {
            if self.peek() == Some(b'/') {
                sign = -1;
            }
            self.i += 1;
            if !self.component(sign) {
                return false;
            }
        }
        true
    }

    fn component(&mut self, sign: i32) -> bool {
        match self.peek() {
            None => false,
            Some(b'(') => {
                self.i += 1;
                self.term(sign) && self.eat(b')')
            }
            Some(b'{') => match self.annotation() {
                Some(inner) => {
                    self.push(inner, sign);
                    true
                }
                None => false,
            },
            Some(c) if c.is_ascii_digit() && !self.at_ten_star() => {
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.i += 1;
                }
                // A factor may carry an annotation ("10{cells}"); it says nothing here.
                self.peek() != Some(b'{') || self.annotation().is_some()
            }
            Some(_) => {
                let Some(sym) = self.simple_unit() else { return false };
                let exp = self.exponent() * sign;
                // An annotation on a unit ("[psi]{gauge}") qualifies it; it changes nothing.
                if self.peek() == Some(b'{') && self.annotation().is_none() {
                    return false;
                }
                self.push(sym, exp);
                true
            }
        }
    }

    fn push(&mut self, sym: &str, exponent: i32) {
        if sym.starts_with("10") {
            return; // 10* and 10^: a factor, not an atom.
        }
        let (atom, prefix) = if sym.starts_with('{') {
            (sym.to_owned(), None)
        } else {
            let (prefix, atom) = split_prefix(sym);
            (atom.to_owned(), prefix)
        };
        self.out.push(Atom { atom, prefix, exponent });
    }

    /// The annotation at the cursor, braces and all.
    fn annotation(&mut self) -> Option<&'a str> {
        let start = self.i;
        if !self.eat(b'{') {
            return None;
        }
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                b'}' => return std::str::from_utf8(&self.s[start..self.i]).ok(),
                b'{' => return None,
                33..=126 => {}
                _ => return None,
            }
        }
        None
    }

    /// The exponent at the cursor, 1 when there is none.
    fn exponent(&mut self) -> i32 {
        let start = self.i;
        let neg = self.peek() == Some(b'-');
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.i += 1;
        }
        if self.peek().is_some_and(|c| c.is_ascii_digit()) {
            let mut e = 0i32;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                // Saturation, not `e * 10 + digit`: the text is valid UCUM however long the run
                // of digits, and the loop would overflow -- panic in a debug build, a silently
                // wrong sign in a release one -- long before the clamp below could catch it.
                e = e.saturating_mul(10).saturating_add(i32::from(self.s[self.i] - b'0'));
                self.i += 1;
            }
            if e > 127 {
                e = 127; // the exponents that matter are small; clamp rather than wrap
            }
            return if neg { -e } else { e };
        }
        self.i = start;
        1
    }

    /// The symbol at the cursor, brackets taken whole, as [`Parser::simple_unit`] reads it.
    fn simple_unit(&mut self) -> Option<&'a str> {
        let start = self.i;
        if self.at_ten_star() {
            self.i += 3;
            return std::str::from_utf8(&self.s[start..self.i]).ok();
        }
        let mut depth = 0;
        while let Some(c) = self.peek() {
            match c {
                b'[' => depth += 1,
                b']' => {
                    if depth == 0 {
                        return None;
                    }
                    depth -= 1;
                }
                _ if depth > 0 => {}
                b'.' | b'/' | b'(' | b')' | b'{' | b'}' | b'+' | b'-' => break,
                c if c.is_ascii_digit() => break,
                c if !(33..=126).contains(&c) => return None,
                _ => {}
            }
            self.i += 1;
        }
        if depth != 0 || self.i == start {
            return None;
        }
        let sym = std::str::from_utf8(&self.s[start..self.i]).ok()?;
        is_atom(sym).then_some(sym)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(raw: &str) -> (Option<String>, UcumStatus) {
        to_ucum(raw)
    }

    #[test]
    fn what_is_as_long_as_a_book_is_no_unit() {
        assert_eq!(map(&"(".repeat(1_000_000)), (None, UcumStatus::Unknown));
        assert_eq!(Unit::from_raw(&"m.".repeat(500)).status, UcumStatus::Unknown);
    }

    #[test]
    fn valid_ucum_stays_exact() {
        for u in [
            "m",
            "s",
            "km/h",
            "m/s2",
            "N.m",
            "Cel",
            "K",
            "%",
            "kg",
            "mbar",
            "kPa",
            "Hz",
            "/min",
            "rad/s",
            "deg",
            "mV",
            "kW",
            "Ohm",
            "us",
            "mm[Hg]",
            "[psi]",
            "10*3/uL",
            "dB",
            "kW.h",
            "m/s/s",
            "{rev}/min",
            "1",
            "L/(100.km)",
            "[mi_i]/h",
            "cal_[15]",
            "kg.m2",
            "s-1",
        ] {
            assert_eq!(map(u), (Some(u.to_owned()), UcumStatus::Exact), "{u}");
        }
    }

    #[test]
    fn engineering_spellings_are_mapped() {
        for (raw, code) in [
            ("°C", "Cel"),
            ("degC", "Cel"),
            ("deg C", "Cel"),
            ("°F", "[degF]"),
            ("°", "deg"),
            ("rpm", "{rev}/min"),
            ("RPM", "{rev}/min"),
            ("U/min", "{rev}/min"),
            ("1/min", "/min"),
            ("mph", "[mi_i]/h"),
            ("kph", "km/h"),
            ("kmh", "km/h"),
            ("Nm", "N.m"),
            ("psi", "[psi]"),
            ("ppm", "[ppm]"),
            ("-", "1"),
            ("m/s²", "m/s2"),
            ("m/s^2", "m/s2"),
            ("m*s^-2", "m.s-2"),
            ("µm", "um"),
            ("μs", "us"),
            ("kΩ", "kOhm"),
            ("N m", "N.m"),
            ("N·m", "N.m"),
            ("kg*m²", "kg.m2"),
            ("1 / s", "/s"),
            ("[km/h]", "km/h"),
            ("(rpm)", "{rev}/min"),
            ("km/sec", "km/s"),
            ("kWh", "kW.h"),
            ("Ah", "A.h"),
            ("m³/h", "m3/h"),
            ("°/s", "deg/s"),
            ("Grad", "deg"),
            ("sec", "s"),
            ("Newton", "N"),
            ("newton", "N"),
            ("NEWTON", "N"),
            ("[nEwToN]", "N"),
            ("Newtons", "N"),
            ("Newton/mm", "N/mm"),
            ("newton*m", "N.m"),
        ] {
            assert_eq!(map(raw), (Some(code.to_owned()), UcumStatus::Mapped), "{raw}");
            assert!(is_valid(code), "{code} must itself be valid");
        }
    }

    #[test]
    fn valid_units_never_hit_the_caseless_table() {
        // Lower-casing would turn these into N.m, mOhm and a knot.
        for u in ["nm", "MOhm", "kN", "ps"] {
            assert_eq!(map(u), (Some(u.to_owned()), UcumStatus::Exact), "{u}");
        }
        // Valid UCUM that a measurement file never means: femto-tonne, milli-barn, giga-rad.
        assert_eq!(map("ft").0.as_deref(), Some("[ft_i]"));
        assert_eq!(map("mb").0.as_deref(), Some("mbar"));
        assert_eq!(map("Grad").0.as_deref(), Some("deg"));
    }

    #[test]
    fn unknown_units_are_annotated() {
        assert_eq!(map("foo bar"), (Some("{foo_bar}".into()), UcumStatus::Annotated));
        assert_eq!(
            map("Fahrzeugeinheit"),
            (Some("{Fahrzeugeinheit}".into()), UcumStatus::Annotated)
        );
        assert_eq!(map("Einheit äöü"), (None, UcumStatus::Unknown));
        assert_eq!(map(""), (None, UcumStatus::None));
    }

    #[test]
    fn invalid_syntax_is_rejected() {
        for u in
            ["", "m/", "/", "km/h/", "((m)", "m)", "{a", "m{a{b}}", "xyz", "Nm", "mph2x", "kg°"]
        {
            assert!(!is_valid(u), "{u}");
        }
        // mph and kph *are* valid UCUM (milli-phot, kilo-phot) -- the reason for the table.
        assert!(is_valid("mph") && is_valid("kph"));
    }

    #[test]
    fn unit_struct() {
        let u = Unit::from_raw("  km/h\0 ");
        assert_eq!(u.raw.as_deref(), Some("km/h"));
        assert_eq!(u.label(), "km/h");
        assert!(Unit::from_raw("   ").is_none());
        assert_eq!(Unit::from_option(None), Unit::none());
    }

    fn atom(sym: &str, prefix: Option<&str>, exp: i32) -> Atom {
        Atom { atom: sym.into(), prefix: prefix.map(str::to_owned), exponent: exp }
    }

    fn got(code: &str) -> Option<Vec<Atom>> {
        analyse(code)
    }

    #[test]
    fn analyse_lists_atoms_and_exponents() {
        assert_eq!(got("m"), Some(vec![atom("m", None, 1)]));
        assert_eq!(got("kg"), Some(vec![atom("g", Some("k"), 1)]));
        assert_eq!(got("km/h"), Some(vec![atom("m", Some("k"), 1), atom("h", None, -1)]));
        assert_eq!(got("m/s2"), Some(vec![atom("m", None, 1), atom("s", None, -2)]));
        assert_eq!(got("N.m"), Some(vec![atom("N", None, 1), atom("m", None, 1)]));
        assert_eq!(got("s-1"), Some(vec![atom("s", None, -1)]));
    }

    #[test]
    fn analyse_divides_the_rest_of_the_term() {
        // a/b.c is a/(b·c); a leading '/' inverts the whole thing.
        assert_eq!(
            got("m/s.h"),
            Some(vec![atom("m", None, 1), atom("s", None, -1), atom("h", None, -1)])
        );
        assert_eq!(got("/min"), Some(vec![atom("min", None, -1)]));
        assert_eq!(got("L/(100.km)"), Some(vec![atom("L", None, 1), atom("m", Some("k"), -1)]));
    }

    #[test]
    fn analyse_keeps_whole_atoms_and_skips_factors() {
        assert_eq!(got("{rev}/min"), Some(vec![atom("{rev}", None, 1), atom("min", None, -1)]));
        assert_eq!(got("[psi]"), Some(vec![atom("[psi]", None, 1)]));
        assert_eq!(got("mm[Hg]"), Some(vec![atom("m[Hg]", Some("m"), 1)]));
        assert_eq!(got("[g]"), Some(vec![atom("[g]", None, 1)]));
        // Numbers, 10* and annotations on a unit carry no atoms.
        assert_eq!(got("10*3/uL"), Some(vec![atom("L", Some("u"), -1)]));
        assert_eq!(got("[psi]{gauge}"), Some(vec![atom("[psi]", None, 1)]));
        assert_eq!(got("1"), Some(vec![]));
    }

    #[test]
    fn analyse_refuses_invalid_text() {
        for u in ["", "m/", "((m)", "Nm", "xyz"] {
            assert_eq!(got(u), None, "{u}");
        }
    }

    /// `is_valid` accepts a run of digits of any length as an exponent, so analyse must clamp
    /// a huge one, not overflow on it: `e * 10 + digit` panicked in a debug build at the very
    /// text the validator lets through, and a clamp that returns before the sign is applied
    /// turned "s-200" into a positive one.
    #[test]
    fn analyse_clamps_huge_exponents_of_either_sign() {
        assert_eq!(got("m200"), Some(vec![atom("m", None, 127)]));
        assert_eq!(got("s-200"), Some(vec![atom("s", None, -127)]));
        assert_eq!(got("m/s99999999999999"), Some(vec![atom("m", None, 1), atom("s", None, -127)]));
        assert_eq!(got("m2147483648"), Some(vec![atom("m", None, 127)]));
        assert_eq!(got("m-2147483648"), Some(vec![atom("m", None, -127)]));
        assert!(
            is_valid("m/s99999999999999"),
            "the validator lets it in, so analyse must survive it"
        );
    }
}
