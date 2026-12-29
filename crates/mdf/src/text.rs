//! Text decoding and the XML of MDF 4 metadata blocks.
//!
//! MD blocks hold small XML documents (`<CNcomment><TX>…</TX><names>…</names></CNcomment>`). A
//! complete XML library is more than this needs; the tolerant reader below understands elements,
//! attributes, text, CDATA, comments, processing instructions and the predefined and numeric
//! entities, and never fails: malformed input yields whatever could be read.

/// Text encodings of MDF string channels and blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Encoding {
    Latin1,
    Utf8,
    Utf16Le,
    Utf16Be,
    /// A Windows code page from the MDF 3.30 ID block.
    CodePage(u16),
}

impl Encoding {
    /// Decode, stopping at the first NUL character.
    pub fn decode(self, bytes: &[u8]) -> String {
        match self {
            Encoding::Latin1 => cut_nul(bytes).iter().map(|&b| b as char).collect(),
            Encoding::Utf8 => {
                let b = cut_nul(bytes);
                let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
                String::from_utf8_lossy(b).into_owned()
            }
            Encoding::Utf16Le | Encoding::Utf16Be => {
                let le = self == Encoding::Utf16Le;
                let units = bytes.as_chunks::<2>().0.iter().map(|c| {
                    if le {
                        u16::from_le_bytes([c[0], c[1]])
                    } else {
                        u16::from_be_bytes([c[0], c[1]])
                    }
                });
                let units: Vec<u16> = units.take_while(|&u| u != 0).collect();
                let units = units.strip_prefix(&[0xFEFF]).unwrap_or(&units);
                String::from_utf16_lossy(units)
            }
            Encoding::CodePage(cp) => {
                let b = cut_nul(bytes);
                match code_page(cp) {
                    Some(enc) => enc.decode_without_bom_handling(b).0.into_owned(),
                    None => Encoding::Latin1.decode(b),
                }
            }
        }
    }

    pub fn name(self) -> String {
        match self {
            Encoding::Latin1 => "Latin-1".into(),
            Encoding::Utf8 => "UTF-8".into(),
            Encoding::Utf16Le => "UTF-16 LE".into(),
            Encoding::Utf16Be => "UTF-16 BE".into(),
            Encoding::CodePage(cp) => format!("code page {cp}"),
        }
    }
}

fn cut_nul(b: &[u8]) -> &[u8] {
    match b.iter().position(|&c| c == 0) {
        Some(i) => &b[..i],
        None => b,
    }
}

fn code_page(cp: u16) -> Option<&'static encoding_rs::Encoding> {
    match cp {
        0 | 28591 => None, // Latin-1 itself
        65001 => Some(encoding_rs::UTF_8),
        1200 => Some(encoding_rs::UTF_16LE),
        1201 => Some(encoding_rs::UTF_16BE),
        932 => Some(encoding_rs::SHIFT_JIS),
        936 => Some(encoding_rs::GBK),
        949 => Some(encoding_rs::EUC_KR),
        950 => Some(encoding_rs::BIG5),
        866 => Some(encoding_rs::IBM866),
        874 => Some(encoding_rs::WINDOWS_874),
        1250..=1258 => encoding_rs::Encoding::for_label(format!("windows-{cp}").as_bytes()),
        28592..=28606 => {
            encoding_rs::Encoding::for_label(format!("iso-8859-{}", cp - 28590).as_bytes())
        }
        _ => None,
    }
}

/// One element of a parsed XML document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XmlNode {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<XmlNode>,
}

impl XmlNode {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    pub fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.name == name)
    }
}

/// Elements nested deeper than this are read as if they were side by side: what walks the tree
/// goes one call deeper for every level.
const MOST_NESTED: usize = 100;

/// Parse an XML document into its root element; `None` when there is no element at all.
pub fn parse_xml(s: &str) -> Option<XmlNode> {
    let mut p = XmlParser { s: s.as_bytes(), pos: 0, src: s };
    let mut stack: Vec<XmlNode> = vec![XmlNode::default()];
    while p.pos < p.s.len() {
        if p.s[p.pos] != b'<' {
            let end = p.find(b"<").unwrap_or(p.s.len());
            let raw = &p.src[p.pos..end];
            stack.last_mut().expect("stack is never empty").text.push_str(&unescape(raw));
            p.pos = end;
            continue;
        }
        let rest = &p.s[p.pos..];
        if rest.starts_with(b"<!--") {
            p.pos = p.find_after(b"-->");
        } else if rest.starts_with(b"<![CDATA[") {
            let start = p.pos + 9;
            let end = p.find(b"]]>").unwrap_or(p.s.len());
            let text = p.src.get(start..end).unwrap_or("");
            stack.last_mut().expect("stack is never empty").text.push_str(text);
            p.pos = (end + 3).min(p.s.len());
        } else if rest.starts_with(b"<?") || rest.starts_with(b"<!") {
            p.pos = p.find_after(b">");
        } else if rest.starts_with(b"</") {
            p.pos = p.find_after(b">");
            if stack.len() > 1 {
                let node = stack.pop().expect("checked length");
                stack.last_mut().expect("stack is never empty").children.push(node);
            }
        } else {
            let (node, self_closing) = p.start_tag();
            if self_closing || stack.len() > MOST_NESTED {
                stack.last_mut().expect("stack is never empty").children.push(node);
            } else {
                stack.push(node);
            }
        }
    }
    while stack.len() > 1 {
        let node = stack.pop().expect("checked length");
        stack.last_mut().expect("stack is never empty").children.push(node);
    }
    stack.pop().and_then(|doc| doc.children.into_iter().next())
}

struct XmlParser<'a> {
    s: &'a [u8],
    pos: usize,
    src: &'a str,
}

impl XmlParser<'_> {
    fn find(&self, pat: &[u8]) -> Option<usize> {
        self.s[self.pos..].windows(pat.len()).position(|w| w == pat).map(|i| i + self.pos)
    }

    fn find_after(&self, pat: &[u8]) -> usize {
        self.find(pat).map(|i| i + pat.len()).unwrap_or(self.s.len())
    }

    /// At `<name attr="v" …>`: the element and whether it closes itself.
    fn start_tag(&mut self) -> (XmlNode, bool) {
        self.pos += 1;
        let name_start = self.pos;
        while self.pos < self.s.len()
            && !matches!(self.s[self.pos], b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')
        {
            self.pos += 1;
        }
        let mut node = XmlNode {
            name: local(&self.src[name_start..self.pos]).to_string(),
            ..Default::default()
        };
        loop {
            while self.pos < self.s.len() && self.s[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            match self.s.get(self.pos) {
                None => return (node, true),
                Some(b'>') => {
                    self.pos += 1;
                    return (node, false);
                }
                Some(b'/') => {
                    self.pos = self.find_after(b">");
                    return (node, true);
                }
                _ => {}
            }
            let key_start = self.pos;
            while self.pos < self.s.len()
                && !matches!(self.s[self.pos], b'=' | b'>' | b'/')
                && !self.s[self.pos].is_ascii_whitespace()
            {
                self.pos += 1;
            }
            let key = local(&self.src[key_start..self.pos]).to_string();
            while self.pos < self.s.len()
                && (self.s[self.pos].is_ascii_whitespace() || self.s[self.pos] == b'=')
            {
                self.pos += 1;
            }
            let value = match self.s.get(self.pos) {
                Some(&q @ (b'"' | b'\'')) => {
                    let start = self.pos + 1;
                    let end = self.s[start..]
                        .iter()
                        .position(|&c| c == q)
                        .map(|i| i + start)
                        .unwrap_or(self.s.len());
                    self.pos = (end + 1).min(self.s.len());
                    unescape(&self.src[start..end])
                }
                _ => String::new(),
            };
            if key.is_empty() {
                // A stray character: step over all of it.
                self.pos += 1;
                while self.pos < self.s.len() && self.s[self.pos] & 0xC0 == 0x80 {
                    self.pos += 1;
                }
            } else if !key.starts_with("xmlns") {
                node.attrs.push((key, value));
            }
        }
    }
}

/// Drop a namespace prefix.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // None is longer. Looking further each time would take for ever in a text full of `&`.
        let Some(end) = rest.bytes().take(13).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let ch = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .map(|h| u32::from_str_radix(h, 16).ok())
                .unwrap_or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The comment and the named properties of an MDF 4 MD block (or plain TX text).
///
/// The comment is the `<TX>` element. Properties are every other leaf below the root: entries of
/// `<common_properties>` are named by their `name` attributes (nested `<tree>`s joined with `.`),
/// other elements by their element names.
pub fn comment_and_properties(text: &str) -> (String, Vec<(String, String)>) {
    let trimmed = text.trim_start();
    if !trimmed.starts_with('<') {
        return (text.to_string(), Vec::new());
    }
    let Some(root) = parse_xml(trimmed) else {
        return (text.to_string(), Vec::new());
    };
    let comment = root.child("TX").map(|t| t.text.trim().to_string()).unwrap_or_default();
    let mut props = Vec::new();
    for child in &root.children {
        if child.name != "TX" {
            flatten(child, "", &mut props);
        }
    }
    (comment, props)
}

fn flatten(node: &XmlNode, prefix: &str, out: &mut Vec<(String, String)>) {
    let own = match node.name.as_str() {
        "common_properties" => None,
        "e" | "tree" | "list" => node.attr("name").map(str::to_string),
        _ => Some(node.name.clone()),
    };
    let path = match (&own, prefix.is_empty()) {
        (None, _) => prefix.to_string(),
        (Some(o), true) => o.clone(),
        (Some(o), false) => format!("{prefix}.{o}"),
    };
    if node.children.is_empty() {
        let text = node.text.trim();
        if !text.is_empty() || !path.is_empty() {
            let mut key = if path.is_empty() { node.name.clone() } else { path };
            if node.name == "e" {
                if let Some(unit) = node.attr("unit") {
                    key = format!("{key} [{unit}]");
                }
            }
            out.push((key, text.to_string()));
        }
        return;
    }
    for c in &node.children {
        flatten(c, &path, out);
    }
}
