//! The DBC text format: a lexer and a forgiving statement parser.

use std::collections::BTreeMap;

use crate::{
    AttrKind, AttrScope, AttrValue, AttributeDef, ByteOrder, Database, Error, Message, Multiplex,
    Node, Signal, ValueType,
};

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    /// A number as written (so that `0-3` in `SG_MUL_VAL_` can be told apart).
    Num(String),
    Str(String),
    Punct(char),
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    line: u32,
    /// First token of its line (after indentation).
    bol: bool,
    /// Starts in the first column: a top-level statement.
    col0: bool,
}

fn lex(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = 1u32;
    let mut bol = true;
    let mut col0 = true;
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            line += 1;
            bol = true;
            col0 = true;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            col0 = false;
            i += 1;
            continue;
        }
        // Not part of the format, but found in real files.
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        let start_line = line;
        let tok = if c == '"' {
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' && matches!(chars.get(i + 1), Some('"') | Some('\\')) {
                    i += 1;
                }
                if chars[i] == '\n' {
                    line += 1;
                }
                s.push(chars[i]);
                i += 1;
            }
            i += 1; // the closing quote (or the end)
            Tok::Str(s)
        } else if c.is_ascii_digit()
            || ((c == '-' || c == '+' || c == '.')
                && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit() || *d == '.'))
        {
            let start = i;
            i += 1;
            while i < chars.len() {
                let d = chars[i];
                let exp_sign = (d == '-' || d == '+') && matches!(chars[i - 1], 'e' | 'E');
                if d.is_ascii_alphanumeric() || d == '.' || exp_sign {
                    i += 1;
                } else {
                    break;
                }
            }
            Tok::Num(chars[start..i].iter().collect())
        } else if c.is_alphanumeric() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            Tok::Ident(chars[start..i].iter().collect())
        } else {
            i += 1;
            Tok::Punct(c)
        };
        out.push(Token { tok, line: start_line, bol, col0 });
        bol = false;
        col0 = false;
    }
    out
}

type R<T> = Result<T, String>;

/// `VAL_`: message id, signal, raw value → text.
type ValueDescriptions = (u32, String, Vec<(i64, String)>);
/// `SG_MUL_VAL_`: message id, signal, multiplexor, value ranges.
type MuxValues = (u32, String, String, Vec<(u64, u64)>);

struct Parser {
    toks: Vec<Token>,
    i: usize,
    db: Database,
    /// `SIG_VALTYPE_`, `VAL_`, comments and attributes may come before their message.
    valtypes: Vec<(u32, String, u8)>,
    sig_comments: Vec<(u32, String, String)>,
    msg_comments: Vec<(u32, String)>,
    node_comments: Vec<(String, String)>,
    values: Vec<ValueDescriptions>,
    mux_vals: Vec<MuxValues>,
    msg_attrs: Vec<(u32, String, AttrValue)>,
    sig_attrs: Vec<(u32, String, String, AttrValue)>,
    node_attrs: Vec<(String, String, AttrValue)>,
}

/// Parse DBC text.
pub fn parse(text: &str) -> Result<Database, Error> {
    let mut p = Parser {
        toks: lex(text),
        i: 0,
        db: Database::default(),
        valtypes: Vec::new(),
        sig_comments: Vec::new(),
        msg_comments: Vec::new(),
        node_comments: Vec::new(),
        values: Vec::new(),
        mux_vals: Vec::new(),
        msg_attrs: Vec::new(),
        sig_attrs: Vec::new(),
        node_attrs: Vec::new(),
    };
    let mut statements = 0;
    while p.i < p.toks.len() {
        let start = p.i;
        let line = p.toks[start].line;
        let r = match p.toks[start].tok.clone() {
            Tok::Ident(kw) => {
                p.i += 1;
                p.statement(&kw)
            }
            other => Err(format!("unexpected {other:?}")),
        };
        match r {
            Ok(true) => statements += 1,
            Ok(false) => {}
            Err(e) => {
                p.db.warnings.push(format!("line {line}: {e}"));
                p.i = p.i.max(start + 1);
                p.recover();
            }
        }
    }
    if statements == 0 && !p.toks.is_empty() {
        return Err(Error::NotDbc("no DBC statements found".into()));
    }
    p.finish();
    Ok(p.db)
}

const KEYWORDS: &[&str] = &[
    "VERSION",
    "NS_",
    "BS_",
    "BU_",
    "BO_",
    "SG_",
    "CM_",
    "BA_DEF_",
    "BA_DEF_DEF_",
    "BA_",
    "VAL_",
    "VAL_TABLE_",
    "SIG_VALTYPE_",
    "SG_MUL_VAL_",
    "EV_",
    "ENVVAR_DATA_",
    "BO_TX_BU_",
    "SIG_GROUP_",
    "SGTYPE_",
    "SIG_TYPE_REF_",
    "BA_DEF_REL_",
    "BA_REL_",
    "BA_DEF_DEF_REL_",
    "BU_SG_REL_",
    "BU_EV_REL_",
    "BU_BO_REL_",
    "CAT_DEF_",
    "CAT_",
    "FILTER",
];

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|t| &t.tok)
    }

    fn at_new_statement(&self) -> bool {
        self.toks.get(self.i).is_none_or(|t| {
            t.col0 || (t.bol && matches!(&t.tok, Tok::Ident(k) if KEYWORDS.contains(&k.as_str())))
        })
    }

    /// Skip to the start of the next statement after an error.
    fn recover(&mut self) {
        while self.i < self.toks.len() && !self.at_new_statement() {
            self.i += 1;
        }
    }

    /// Skip a statement this parser does not read: through its `;`, or to the next statement.
    fn skip_statement(&mut self) {
        while self.i < self.toks.len() && !self.at_new_statement() {
            self.i += 1;
            if self.toks[self.i - 1].tok == Tok::Punct(';') {
                return;
            }
        }
    }

    fn next(&mut self) -> R<Tok> {
        let t = self.toks.get(self.i).map(|t| t.tok.clone()).ok_or("unexpected end of file")?;
        self.i += 1;
        Ok(t)
    }

    fn punct(&mut self, c: char) -> R<()> {
        match self.next()? {
            Tok::Punct(p) if p == c => Ok(()),
            other => Err(format!("expected '{c}', found {other:?}")),
        }
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(&Tok::Punct(c)) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn ident(&mut self) -> R<String> {
        match self.next()? {
            Tok::Ident(s) => Ok(s),
            other => Err(format!("expected a name, found {other:?}")),
        }
    }

    fn string(&mut self) -> R<String> {
        match self.next()? {
            Tok::Str(s) => Ok(s),
            other => Err(format!("expected a string, found {other:?}")),
        }
    }

    fn num_text(&mut self) -> R<String> {
        match self.next()? {
            Tok::Num(s) => Ok(s),
            other => Err(format!("expected a number, found {other:?}")),
        }
    }

    fn float(&mut self) -> R<f64> {
        let s = self.num_text()?;
        s.parse::<f64>().map_err(|_| format!("bad number {s:?}"))
    }

    fn int(&mut self) -> R<i64> {
        let s = self.num_text()?;
        s.parse::<i64>()
            .or_else(|_| s.parse::<f64>().map(|f| f as i64))
            .map_err(|_| format!("bad integer {s:?}"))
    }

    /// A message identifier as written (bit 31 marks an extended frame).
    fn msg_id(&mut self) -> R<u32> {
        let v = self.int()?;
        u32::try_from(v).map_err(|_| format!("bad message id {v}"))
    }

    fn end(&mut self) -> R<()> {
        // A missing `;` before the next statement is forgiven.
        if self.eat(';') || self.at_new_statement() {
            Ok(())
        } else {
            Err(format!("expected ';', found {:?}", self.peek()))
        }
    }

    fn statement(&mut self, kw: &str) -> R<bool> {
        match kw {
            "VERSION" => {
                self.db.version = self.string()?;
            }
            "NS_" | "BS_" => {
                // Lists of keywords / bit timing: nothing to keep.
                while self.i < self.toks.len() && !self.toks[self.i].col0 {
                    self.i += 1;
                }
            }
            "BU_" => {
                self.eat(':');
                while !self.at_new_statement() {
                    match self.next()? {
                        Tok::Ident(n) => self.db.nodes.push(Node { name: n, ..Default::default() }),
                        Tok::Punct(',') => {}
                        other => return Err(format!("unexpected {other:?} in the node list")),
                    }
                }
            }
            "BO_" => self.message()?,
            "SG_" => self.signal()?,
            "CM_" => self.comment()?,
            "BA_DEF_" => self.attribute_def()?,
            "BA_DEF_DEF_" => {
                let name = self.string()?;
                let value = self.attr_value()?;
                self.end()?;
                let def = self.db.attribute_defs.entry(name).or_insert(AttributeDef {
                    scope: AttrScope::Database,
                    kind: AttrKind::String,
                    default: None,
                });
                def.default = Some(value);
            }
            "BA_" => self.attribute()?,
            "VAL_" => {
                if !matches!(self.peek(), Some(Tok::Num(_))) {
                    // Values of an environment variable.
                    self.skip_statement();
                    return Ok(true);
                }
                let id = self.msg_id()?;
                let sig = self.ident()?;
                let table = self.value_pairs()?;
                self.values.push((id, sig, table));
            }
            "VAL_TABLE_" => {
                let name = self.ident()?;
                let table = self.value_pairs()?;
                self.db.value_tables.insert(name, table);
            }
            "SIG_VALTYPE_" => {
                let id = self.msg_id()?;
                let sig = self.ident()?;
                self.eat(':');
                let t = self.int()?;
                self.end()?;
                self.valtypes.push((id, sig, t.clamp(0, 255) as u8));
            }
            "SG_MUL_VAL_" => {
                let id = self.msg_id()?;
                let sig = self.ident()?;
                let switch = self.ident()?;
                let mut ranges = Vec::new();
                loop {
                    let lo = self.num_text()?;
                    // `0-3` lexes as `0` and `-3`.
                    let hi = self.num_text()?;
                    let lo: u64 = lo.parse().map_err(|_| format!("bad range start {lo:?}"))?;
                    let hi: u64 = hi
                        .trim_start_matches('-')
                        .parse()
                        .map_err(|_| format!("bad range end {hi:?}"))?;
                    ranges.push((lo, hi));
                    if !self.eat(',') {
                        break;
                    }
                }
                self.end()?;
                self.mux_vals.push((id, sig, switch, ranges));
            }
            _ => {
                self.skip_statement();
                return Ok(KEYWORDS.contains(&kw));
            }
        }
        Ok(true)
    }

    fn value_pairs(&mut self) -> R<Vec<(i64, String)>> {
        let mut out = Vec::new();
        while let Some(Tok::Num(_)) = self.peek() {
            let v = self.int()?;
            let t = self.string()?;
            out.push((v, t));
        }
        self.end()?;
        Ok(out)
    }

    fn message(&mut self) -> R<()> {
        let raw = self.msg_id()?;
        let name = self.ident()?;
        self.punct(':')?;
        let size = self.int()?;
        let transmitter = match self.peek() {
            Some(Tok::Ident(_)) if !self.at_new_statement() => self.ident()?,
            _ => String::new(),
        };
        let size = u32::try_from(size).map_err(|_| format!("bad size {size} of {name}"))?;
        self.db.messages.push(Message {
            id: raw & 0x1FFF_FFFF,
            extended: raw & 0x8000_0000 != 0,
            name,
            size,
            transmitter,
            signals: Vec::new(),
            comment: None,
            attributes: BTreeMap::new(),
        });
        Ok(())
    }

    fn signal(&mut self) -> R<()> {
        let line = self.toks[self.i - 1].line;
        let name = self.ident()?;
        let multiplex = match self.peek() {
            Some(Tok::Ident(m)) => {
                let m = m.clone();
                self.i += 1;
                parse_mux(&m).ok_or_else(|| format!("bad multiplexer indicator {m:?}"))?
            }
            _ => Multiplex::None,
        };
        self.punct(':')?;
        let start = self.int()?;
        self.punct('|')?;
        let size = self.int()?;
        self.punct('@')?;
        let order = self.num_text()?;
        let byte_order = match order.as_str() {
            "0" => ByteOrder::BigEndian,
            "1" => ByteOrder::LittleEndian,
            // `@1+` can lex as `1` and `+`, but `@1` directly followed by digits cannot occur.
            other => return Err(format!("bad byte order {other:?}")),
        };
        let signed = match self.next()? {
            Tok::Punct('+') => false,
            Tok::Punct('-') => true,
            other => return Err(format!("expected + or -, found {other:?}")),
        };
        self.punct('(')?;
        let factor = self.float()?;
        self.punct(',')?;
        let offset = self.float()?;
        self.punct(')')?;
        self.punct('[')?;
        let min = self.float()?;
        self.punct('|')?;
        let max = self.float()?;
        self.punct(']')?;
        let unit = self.string()?;
        let mut receivers = Vec::new();
        while self.toks.get(self.i).is_some_and(|t| t.line == line) && !self.at_new_statement() {
            match self.next()? {
                Tok::Ident(r) => receivers.push(r),
                Tok::Punct(',') => {}
                other => return Err(format!("unexpected {other:?} among receivers")),
            }
        }
        if !(0..=511).contains(&start) || !(1..=64).contains(&size) {
            return Err(format!("signal {name}: start bit {start}, size {size} out of range"));
        }
        let msg = self
            .db
            .messages
            .last_mut()
            .ok_or_else(|| format!("signal {name} outside a message"))?;
        msg.signals.push(Signal {
            name,
            start_bit: start as u32,
            size: size as u32,
            byte_order,
            signed,
            value_type: ValueType::Integer,
            factor,
            offset,
            min,
            max,
            unit,
            receivers,
            multiplex,
            mux_ranges: None,
            value_table: Vec::new(),
            comment: None,
            attributes: BTreeMap::new(),
        });
        Ok(())
    }

    fn comment(&mut self) -> R<()> {
        match self.next()? {
            Tok::Str(s) => self.db.comment = Some(s),
            Tok::Ident(k) if k == "BU_" => {
                let n = self.ident()?;
                let s = self.string()?;
                self.node_comments.push((n, s));
            }
            Tok::Ident(k) if k == "BO_" => {
                let id = self.msg_id()?;
                let s = self.string()?;
                self.msg_comments.push((id, s));
            }
            Tok::Ident(k) if k == "SG_" => {
                let id = self.msg_id()?;
                let sig = self.ident()?;
                let s = self.string()?;
                self.sig_comments.push((id, sig, s));
            }
            Tok::Ident(k) if k == "EV_" => {
                self.ident()?;
                self.string()?;
            }
            other => return Err(format!("unexpected {other:?} in a comment")),
        }
        self.end()
    }

    fn attribute_def(&mut self) -> R<()> {
        let scope = match self.peek() {
            Some(Tok::Ident(k)) => {
                let s = match k.as_str() {
                    "BU_" => AttrScope::Node,
                    "BO_" => AttrScope::Message,
                    "SG_" => AttrScope::Signal,
                    "EV_" => AttrScope::EnvVar,
                    _ => AttrScope::Relation,
                };
                self.i += 1;
                s
            }
            _ => AttrScope::Database,
        };
        let name = self.string()?;
        let kind = match self.ident()?.as_str() {
            "INT" => AttrKind::Int(self.int()?, self.int()?),
            "HEX" => AttrKind::Hex(self.int()?, self.int()?),
            "FLOAT" => AttrKind::Float(self.float()?, self.float()?),
            "STRING" => AttrKind::String,
            "ENUM" => {
                let mut names = Vec::new();
                while let Some(Tok::Str(_)) = self.peek() {
                    names.push(self.string()?);
                    if !self.eat(',') {
                        break;
                    }
                }
                AttrKind::Enum(names)
            }
            other => return Err(format!("unknown attribute type {other}")),
        };
        self.end()?;
        let default = self.db.attribute_defs.get(&name).and_then(|d| d.default.clone());
        self.db.attribute_defs.insert(name, AttributeDef { scope, kind, default });
        Ok(())
    }

    fn attr_value(&mut self) -> R<AttrValue> {
        match self.next()? {
            Tok::Str(s) => Ok(AttrValue::Text(s)),
            Tok::Num(n) => Ok(n
                .parse::<i64>()
                .map(AttrValue::Int)
                .or_else(|_| n.parse::<f64>().map(AttrValue::Float))
                .map_err(|_| format!("bad attribute value {n:?}"))?),
            other => Err(format!("expected an attribute value, found {other:?}")),
        }
    }

    fn attribute(&mut self) -> R<()> {
        let name = self.string()?;
        match self.peek().cloned() {
            Some(Tok::Ident(k)) if k == "BU_" => {
                self.i += 1;
                let n = self.ident()?;
                let v = self.attr_value()?;
                self.node_attrs.push((n, name, v));
            }
            Some(Tok::Ident(k)) if k == "BO_" => {
                self.i += 1;
                let id = self.msg_id()?;
                let v = self.attr_value()?;
                self.msg_attrs.push((id, name, v));
            }
            Some(Tok::Ident(k)) if k == "SG_" => {
                self.i += 1;
                let id = self.msg_id()?;
                let sig = self.ident()?;
                let v = self.attr_value()?;
                self.sig_attrs.push((id, sig, name, v));
            }
            Some(Tok::Ident(k)) if k == "EV_" => {
                self.i += 1;
                self.ident()?;
                self.attr_value()?;
            }
            _ => {
                let v = self.attr_value()?;
                self.db.attributes.insert(name, v);
            }
        }
        self.end()
    }

    /// Attach what referred to messages and signals by id and name.
    fn finish(&mut self) {
        let db = &mut self.db;
        let mut warnings = Vec::new();
        let mut index: BTreeMap<u32, usize> = BTreeMap::new();
        for (i, m) in db.messages.iter().enumerate() {
            if index.insert(m.dbc_id(), i).is_some() {
                warnings.push(format!("message id {:#x} is defined twice", m.dbc_id()));
            }
        }
        macro_rules! with_signal {
            ($id:expr, $sig:expr, $what:expr, |$s:ident| $body:expr) => {
                match index.get(&$id).map(|&i| &mut db.messages[i]) {
                    Some(m) => match m.signals.iter_mut().find(|x| x.name == *$sig) {
                        Some($s) => $body,
                        None => warnings
                            .push(format!("{} for unknown signal {}.{}", $what, m.name, $sig)),
                    },
                    None => warnings.push(format!("{} for unknown message {:#x}", $what, $id)),
                }
            };
        }
        for (id, sig, t) in std::mem::take(&mut self.valtypes) {
            with_signal!(id, &sig, "SIG_VALTYPE_", |s| {
                s.value_type = match (t, s.size) {
                    (1, 32) => ValueType::Float32,
                    (2, 64) => ValueType::Float64,
                    (0, _) => ValueType::Integer,
                    _ => {
                        warnings.push(format!(
                            "signal {sig}: value type {t} does not fit {} bits",
                            s.size
                        ));
                        ValueType::Integer
                    }
                }
            });
        }
        for (id, sig, table) in std::mem::take(&mut self.values) {
            with_signal!(id, &sig, "VAL_", |s| s.value_table = table);
        }
        for (id, sig, text) in std::mem::take(&mut self.sig_comments) {
            with_signal!(id, &sig, "comment", |s| s.comment = Some(text));
        }
        for (id, sig, name, v) in std::mem::take(&mut self.sig_attrs) {
            with_signal!(id, &sig, "attribute", |s| {
                s.attributes.insert(name, v);
            });
        }
        for (id, sig, switch, ranges) in std::mem::take(&mut self.mux_vals) {
            with_signal!(id, &sig, "SG_MUL_VAL_", |s| s.mux_ranges = Some((switch, ranges)));
        }
        for (id, text) in std::mem::take(&mut self.msg_comments) {
            match index.get(&id) {
                Some(&i) => db.messages[i].comment = Some(text),
                None => warnings.push(format!("comment for unknown message {id:#x}")),
            }
        }
        for (id, name, v) in std::mem::take(&mut self.msg_attrs) {
            match index.get(&id) {
                Some(&i) => {
                    db.messages[i].attributes.insert(name, v);
                }
                None => warnings.push(format!("attribute for unknown message {id:#x}")),
            }
        }
        for (n, text) in std::mem::take(&mut self.node_comments) {
            if let Some(node) = db.nodes.iter_mut().find(|x| x.name == n) {
                node.comment = Some(text);
            }
        }
        for (n, name, v) in std::mem::take(&mut self.node_attrs) {
            if let Some(node) = db.nodes.iter_mut().find(|x| x.name == n) {
                node.attributes.insert(name, v);
            }
        }
        // A pseudo message holding unused signals is not a message.
        db.messages.retain(|m| m.name != "VECTOR__INDEPENDENT_SIG_MSG");
        db.warnings.extend(warnings);
    }
}

fn parse_mux(m: &str) -> Option<Multiplex> {
    if m == "M" {
        return Some(Multiplex::Multiplexor);
    }
    let rest = m.strip_prefix('m')?;
    if let Some(k) = rest.strip_suffix('M') {
        return k.parse().ok().map(Multiplex::MultiplexedMultiplexor);
    }
    rest.parse().ok().map(Multiplex::Multiplexed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_and_recovery() {
        let text = r#"VERSION "1.0"
NS_ :
	CM_
	BA_
BS_:
BU_: A B
BO_ 2147484416 Ext: 8 A
 SG_ S1 M : 7|8@0+ (1,0) [0|255] "" B
 SG_ S2 m3 : 8|8@1- (0.5,-1) [-64|63] "°C" A,B
 SG_ Broken : x|8@1+ (1,0) [0|1] "" B
 SG_ S3 m1M : 16|4@1+ (1,0) [0|1] "" B
 SG_ S4 : 20|4@1+ (1,0) [0|1] "" B
BO_ 100 Std: 8 Vector__XXX
CM_ "db comment";
CM_ BO_ 2147484416 "a
multi-line comment with a \"quote\"";
CM_ SG_ 100 Missing "no such signal";
BA_DEF_ BO_ "GenMsgCycleTime" INT 0 10000;
BA_DEF_DEF_ "GenMsgCycleTime" 100;
BA_ "GenMsgCycleTime" BO_ 2147484416 20;
BA_ "ProtocolType" "J1939";
VAL_ 2147484416 S1 0 "zero" 3 "three" ;
SG_MUL_VAL_ 2147484416 S4 S3 1-2, 5-5;
FOO bar baz;
"#;
        let db = parse(text).unwrap();
        assert_eq!(db.version, "1.0");
        assert_eq!(db.nodes.len(), 2);
        assert_eq!(db.comment.as_deref(), Some("db comment"));
        let m = &db.messages[0];
        assert_eq!((m.id, m.extended, m.size), (0x300, true, 8));
        assert_eq!(m.comment.as_deref(), Some("a\nmulti-line comment with a \"quote\""));
        let names: Vec<&str> = m.signals.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["S1", "S2", "S3", "S4"], "the broken signal is skipped");
        assert_eq!(m.signals[1].multiplex, Multiplex::Multiplexed(3));
        assert_eq!(m.signals[1].offset, -1.0);
        assert_eq!(m.signals[1].receivers, ["A", "B"]);
        assert_eq!(m.signals[1].unit, "°C");
        assert_eq!(m.signals[2].multiplex, Multiplex::MultiplexedMultiplexor(1));
        assert_eq!(m.signals[3].mux_ranges, Some(("S3".into(), vec![(1, 2), (5, 5)])));
        assert_eq!(m.signals[0].value_table, vec![(0, "zero".into()), (3, "three".into())]);
        assert_eq!(db.cycle_time_ms(m), Some(20.0));
        assert_eq!(db.cycle_time_ms(&db.messages[1]), Some(100.0), "default");
        assert!(db.is_j1939());
        assert_eq!(db.warnings.len(), 2, "{:?}", db.warnings);
    }

    #[test]
    fn not_a_dbc() {
        assert!(parse("hello world").is_err());
        assert!(parse("").unwrap().messages.is_empty());
    }
}
