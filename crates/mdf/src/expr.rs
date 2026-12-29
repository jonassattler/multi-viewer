//! Formulas of MDF 4 algebraic conversions and MDF 3 ASAM-MCD2 text formulas.
//!
//! The variable is `X` (MDF 4.1+), `X1` (MDF 3, MDF 4.0) or lower case. Operators, by rising
//! precedence: `||`, `&&`, `|`, `^^` (xor), `&`, comparisons (`== != < <= > >=`), shifts (`<< >>`),
//! `+ -`, `* / %`, unary `- + ! ~`, power `^` / `**` (right associative). Comparisons and logic
//! give 1 or 0. Functions: abs sign sqrt exp ln log log10 sin cos tan asin acos atan atan2 sinh
//! cosh tanh floor ceil round trunc min max pow fmod. Constants: PI, E, INF, NAN.

use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f64),
    X,
    Neg(Box<Expr>),
    Not(Box<Expr>),
    BitNot(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Call(Func, Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Or,
    And,
    BitOr,
    BitXor,
    BitAnd,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Shl,
    Shr,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Func {
    Abs,
    Sign,
    Sqrt,
    Exp,
    Ln,
    Log10,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Sinh,
    Cosh,
    Tanh,
    Floor,
    Ceil,
    Round,
    Trunc,
    Min,
    Max,
    Pow,
    Fmod,
}

impl Func {
    fn by_name(name: &str) -> Option<(Func, usize)> {
        Some(match name.to_ascii_lowercase().as_str() {
            "abs" => (Func::Abs, 1),
            "sign" | "sgn" => (Func::Sign, 1),
            "sqrt" => (Func::Sqrt, 1),
            "exp" => (Func::Exp, 1),
            "ln" | "log" => (Func::Ln, 1),
            "log10" => (Func::Log10, 1),
            "sin" => (Func::Sin, 1),
            "cos" => (Func::Cos, 1),
            "tan" => (Func::Tan, 1),
            "asin" | "arcsin" => (Func::Asin, 1),
            "acos" | "arccos" => (Func::Acos, 1),
            "atan" | "arctan" => (Func::Atan, 1),
            "atan2" => (Func::Atan2, 2),
            "sinh" => (Func::Sinh, 1),
            "cosh" => (Func::Cosh, 1),
            "tanh" => (Func::Tanh, 1),
            "floor" => (Func::Floor, 1),
            "ceil" => (Func::Ceil, 1),
            "round" => (Func::Round, 1),
            "trunc" => (Func::Trunc, 1),
            "min" => (Func::Min, 2),
            "max" => (Func::Max, 2),
            "pow" => (Func::Pow, 2),
            "fmod" | "mod" => (Func::Fmod, 2),
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub pos: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at character {}", self.message, self.pos)
    }
}

/// Nesting deeper than this is refused rather than risking the stack.
const MAX_DEPTH: usize = 1000;
/// So are more operators than this, each of which is a level of its own: `X+X+X` is `(X+X)+X`.
const MAX_OPERATORS: usize = 2000;

pub fn parse(src: &str) -> Result<Expr, ParseError> {
    let mut p = Parser { s: src.as_bytes(), pos: 0, depth: 0, operators: 0 };
    let e = p.expr(0)?;
    p.ws();
    if p.pos < p.s.len() {
        return Err(p.error("unexpected text"));
    }
    Ok(e)
}

struct Parser<'a> {
    s: &'a [u8],
    pos: usize,
    depth: usize,
    operators: usize,
}

/// Binary operators by precedence level (lowest first).
const LEVELS: &[&[(&str, Op)]] = &[
    &[("||", Op::Or)],
    &[("&&", Op::And)],
    &[("|", Op::BitOr)],
    &[("^^", Op::BitXor)],
    &[("&", Op::BitAnd)],
    &[
        ("==", Op::Eq),
        ("!=", Op::Ne),
        ("<>", Op::Ne),
        ("<=", Op::Le),
        (">=", Op::Ge),
        ("<", Op::Lt),
        (">", Op::Gt),
        ("=", Op::Eq),
    ],
    &[("<<", Op::Shl), (">>", Op::Shr)],
    &[("+", Op::Add), ("-", Op::Sub)],
    &[("*", Op::Mul), ("/", Op::Div), ("%", Op::Rem)],
];

impl Parser<'_> {
    fn error(&self, message: &str) -> ParseError {
        ParseError { pos: self.pos, message: message.to_string() }
    }

    fn ws(&mut self) {
        while self.pos < self.s.len() && self.s[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek_op(&mut self, level: usize) -> Option<(usize, Op)> {
        self.ws();
        let rest = &self.s[self.pos..];
        for &(text, op) in LEVELS[level] {
            if rest.starts_with(text.as_bytes()) {
                // `*` must not be the start of `**`, `|` not of `||`, `&` not of `&&`, `<` not `<<`.
                let next = rest.get(text.len()).copied();
                let clash = match text {
                    "*" => next == Some(b'*'),
                    "|" => next == Some(b'|'),
                    "&" => next == Some(b'&'),
                    "<" => matches!(next, Some(b'<' | b'=' | b'>')),
                    ">" => matches!(next, Some(b'>' | b'=')),
                    "=" => next == Some(b'='),
                    _ => false,
                };
                if !clash {
                    return Some((text.len(), op));
                }
            }
        }
        None
    }

    fn expr(&mut self, level: usize) -> Result<Expr, ParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error("formula nests too deeply"));
        }
        let r = if level == LEVELS.len() { self.unary() } else { self.binary(level) };
        self.depth -= 1;
        r
    }

    fn binary(&mut self, level: usize) -> Result<Expr, ParseError> {
        let mut lhs = self.expr(level + 1)?;
        while let Some((len, op)) = self.peek_op(level) {
            self.pos += len;
            self.operators += 1;
            if self.operators > MAX_OPERATORS {
                return Err(self.error("formula has too many operators"));
            }
            let rhs = self.expr(level + 1)?;
            lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        self.ws();
        match self.s.get(self.pos) {
            Some(b'-') => {
                self.pos += 1;
                Ok(Expr::Neg(Box::new(self.expr(LEVELS.len())?)))
            }
            Some(b'+') => {
                self.pos += 1;
                self.expr(LEVELS.len())
            }
            Some(b'!') if self.s.get(self.pos + 1) != Some(&b'=') => {
                self.pos += 1;
                Ok(Expr::Not(Box::new(self.expr(LEVELS.len())?)))
            }
            Some(b'~') => {
                self.pos += 1;
                Ok(Expr::BitNot(Box::new(self.expr(LEVELS.len())?)))
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<Expr, ParseError> {
        let base = self.atom()?;
        self.ws();
        let rest = &self.s[self.pos..];
        let len = if rest.starts_with(b"**") {
            2
        } else if rest.starts_with(b"^") && !rest.starts_with(b"^^") {
            1
        } else {
            return Ok(base);
        };
        self.pos += len;
        // Right associative, and binds tighter than a unary minus on its left: -2^2 = -4.
        let exp = self.expr(LEVELS.len())?;
        Ok(Expr::Bin(Op::Pow, Box::new(base), Box::new(exp)))
    }

    fn atom(&mut self) -> Result<Expr, ParseError> {
        self.ws();
        let Some(&c) = self.s.get(self.pos) else {
            return Err(self.error("formula ends early"));
        };
        if c == b'(' {
            self.pos += 1;
            let e = self.expr(0)?;
            self.ws();
            if self.s.get(self.pos) != Some(&b')') {
                return Err(self.error("missing ')'"));
            }
            self.pos += 1;
            return Ok(e);
        }
        if c.is_ascii_digit() || c == b'.' {
            return self.number();
        }
        if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            let start = self.pos;
            while self.pos < self.s.len()
                && (self.s[self.pos].is_ascii_alphanumeric()
                    || matches!(self.s[self.pos], b'_' | b'$'))
            {
                self.pos += 1;
            }
            let name = std::str::from_utf8(&self.s[start..self.pos]).unwrap_or("");
            self.ws();
            if self.s.get(self.pos) == Some(&b'(') {
                let Some((func, arity)) = Func::by_name(name) else {
                    self.pos = start;
                    return Err(self.error(&format!("unknown function '{name}'")));
                };
                self.pos += 1;
                let mut args = Vec::new();
                self.ws();
                if self.s.get(self.pos) != Some(&b')') {
                    loop {
                        args.push(self.expr(0)?);
                        self.ws();
                        match self.s.get(self.pos) {
                            Some(b',') => self.pos += 1,
                            Some(b')') => break,
                            _ => return Err(self.error("expected ',' or ')'")),
                        }
                    }
                }
                self.pos += 1;
                if args.len() != arity {
                    return Err(self.error(&format!("{name} takes {arity} argument(s)")));
                }
                return Ok(Expr::Call(func, args));
            }
            return match name {
                "X" | "x" | "X1" | "x1" => Ok(Expr::X),
                "PI" | "pi" => Ok(Expr::Num(std::f64::consts::PI)),
                "E" | "e" => Ok(Expr::Num(std::f64::consts::E)),
                "INF" | "inf" | "Inf" => Ok(Expr::Num(f64::INFINITY)),
                "NAN" | "NaN" | "nan" => Ok(Expr::Num(f64::NAN)),
                _ => {
                    self.pos = start;
                    Err(self.error(&format!("unknown name '{name}'")))
                }
            };
        }
        Err(self.error("unexpected character"))
    }

    fn number(&mut self) -> Result<Expr, ParseError> {
        let start = self.pos;
        let s = self.s;
        if s[start..].starts_with(b"0x") || s[start..].starts_with(b"0X") {
            self.pos += 2;
            while self.pos < s.len() && s[self.pos].is_ascii_hexdigit() {
                self.pos += 1;
            }
            let text = std::str::from_utf8(&s[start + 2..self.pos]).unwrap_or("");
            return u64::from_str_radix(text, 16)
                .map(|v| Expr::Num(v as f64))
                .map_err(|_| self.error("bad hexadecimal number"));
        }
        while self.pos < s.len() && (s[self.pos].is_ascii_digit() || s[self.pos] == b'.') {
            self.pos += 1;
        }
        if self.pos < s.len() && matches!(s[self.pos], b'e' | b'E') {
            let mut p = self.pos + 1;
            if p < s.len() && matches!(s[p], b'+' | b'-') {
                p += 1;
            }
            if p < s.len() && s[p].is_ascii_digit() {
                while p < s.len() && s[p].is_ascii_digit() {
                    p += 1;
                }
                self.pos = p;
            }
        }
        let text = std::str::from_utf8(&s[start..self.pos]).unwrap_or("");
        text.parse()
            .map(Expr::Num)
            .map_err(|_| ParseError { pos: start, message: format!("bad number '{text}'") })
    }
}

fn truth(v: f64) -> bool {
    v != 0.0 && !v.is_nan()
}

fn int(v: f64) -> i64 {
    v as i64
}

impl Expr {
    pub fn eval(&self, x: f64) -> f64 {
        match self {
            Expr::Num(v) => *v,
            Expr::X => x,
            Expr::Neg(e) => -e.eval(x),
            Expr::Not(e) => (!truth(e.eval(x))) as u8 as f64,
            Expr::BitNot(e) => !int(e.eval(x)) as f64,
            Expr::Bin(op, a, b) => {
                let a = a.eval(x);
                // Both sides are evaluated: formulas are pure, so short-circuiting changes nothing.
                let b = b.eval(x);
                match op {
                    Op::Or => (truth(a) || truth(b)) as u8 as f64,
                    Op::And => (truth(a) && truth(b)) as u8 as f64,
                    Op::BitOr => (int(a) | int(b)) as f64,
                    Op::BitXor => (int(a) ^ int(b)) as f64,
                    Op::BitAnd => (int(a) & int(b)) as f64,
                    Op::Eq => (a == b) as u8 as f64,
                    Op::Ne => (a != b) as u8 as f64,
                    Op::Lt => (a < b) as u8 as f64,
                    Op::Le => (a <= b) as u8 as f64,
                    Op::Gt => (a > b) as u8 as f64,
                    Op::Ge => (a >= b) as u8 as f64,
                    Op::Shl => int(a).checked_shl(int(b).clamp(0, 63) as u32).unwrap_or(0) as f64,
                    Op::Shr => int(a).checked_shr(int(b).clamp(0, 63) as u32).unwrap_or(0) as f64,
                    Op::Add => a + b,
                    Op::Sub => a - b,
                    Op::Mul => a * b,
                    Op::Div => a / b,
                    Op::Rem => a % b,
                    Op::Pow => a.powf(b),
                }
            }
            Expr::Call(f, args) => {
                let a = args.first().map(|e| e.eval(x)).unwrap_or(f64::NAN);
                let b = args.get(1).map(|e| e.eval(x)).unwrap_or(f64::NAN);
                match f {
                    Func::Abs => a.abs(),
                    Func::Sign => {
                        if a > 0.0 {
                            1.0
                        } else if a < 0.0 {
                            -1.0
                        } else {
                            a
                        }
                    }
                    Func::Sqrt => a.sqrt(),
                    Func::Exp => a.exp(),
                    Func::Ln => a.ln(),
                    Func::Log10 => a.log10(),
                    Func::Sin => a.sin(),
                    Func::Cos => a.cos(),
                    Func::Tan => a.tan(),
                    Func::Asin => a.asin(),
                    Func::Acos => a.acos(),
                    Func::Atan => a.atan(),
                    Func::Atan2 => a.atan2(b),
                    Func::Sinh => a.sinh(),
                    Func::Cosh => a.cosh(),
                    Func::Tanh => a.tanh(),
                    Func::Floor => a.floor(),
                    Func::Ceil => a.ceil(),
                    Func::Round => a.round(),
                    Func::Trunc => a.trunc(),
                    Func::Min => a.min(b),
                    Func::Max => a.max(b),
                    Func::Pow => a.powf(b),
                    Func::Fmod => a % b,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(s: &str, x: f64) -> f64 {
        parse(s).unwrap_or_else(|e| panic!("{s}: {e}")).eval(x)
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(ev("X * 2 + 1", 3.0), 7.0);
        assert_eq!(ev("1 + X1 * 2", 3.0), 7.0);
        assert_eq!(ev("(1 + x) * 2", 3.0), 8.0);
        assert_eq!(ev("2 ^ 3 ^ 2", 0.0), 512.0);
        assert_eq!(ev("2 ** 10", 0.0), 1024.0);
        assert_eq!(ev("-2 ^ 2", 0.0), -4.0);
        assert_eq!(ev("10 % 4", 0.0), 2.0);
        assert_eq!(ev("1.5e3 + .5", 0.0), 1500.5);
        assert_eq!(ev("0x10 + 1", 0.0), 17.0);
        assert_eq!(ev("X - -1", 1.0), 2.0);
    }

    #[test]
    fn logic_bits_and_functions() {
        assert_eq!(ev("X > 2 && X < 5", 3.0), 1.0);
        assert_eq!(ev("X > 2 || X < -5", 0.0), 0.0);
        assert_eq!(ev("!(X == 3)", 3.0), 0.0);
        assert_eq!(ev("X != 3", 3.0), 0.0);
        assert_eq!(ev("(X >> 4) & 0xF", 0xAB as f64), 10.0);
        assert_eq!(ev("1 << 4 | 1", 0.0), 17.0);
        assert_eq!(ev("~0", 0.0), -1.0);
        assert!((ev("X * 2 + sin(X) - 1", 1.0) - (1.0 + 1f64.sin())).abs() < 1e-15);
        assert_eq!(ev("max(X, 2) + min(1, abs(-3))", 1.0), 3.0);
        assert_eq!(ev("pow(2, X)", 3.0), 8.0);
        assert_eq!(ev("sqrt(16) + floor(1.7) + ceil(1.2) + round(2.5)", 0.0), 10.0);
        assert!((ev("PI", 0.0) - std::f64::consts::PI).abs() < 1e-15);
        assert!(ev("NAN", 0.0).is_nan());
        assert_eq!(ev("INF", 0.0), f64::INFINITY);
        assert_eq!(ev("log10(1000) + ln(E)", 0.0), 4.0);
    }

    #[test]
    fn errors_point_at_the_problem() {
        for bad in ["", "X +", "(X", "foo(X)", "Y", "1..2", "max(1)", "X $ 2", "2 3"] {
            assert!(parse(bad).is_err(), "{bad:?} parses");
        }
        let deep = "(".repeat(10_000) + "X" + &")".repeat(10_000);
        assert!(parse(&deep).is_err());
    }
}
