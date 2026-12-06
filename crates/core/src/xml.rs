//! A small, byte-offset-preserving XML tokenizer.
//!
//! The engine never re-serializes XML it did not change, so it needs exact byte
//! spans for elements, not a DOM. This tokenizer covers what OOXML parts use:
//! elements, attributes, text, entity references, comments, CDATA, processing
//! instructions and DOCTYPE (the last four are skipped).

use crate::error::{Error, Result};
use memchr::memchr;
use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokKind {
    /// `<name ...>`
    Start,
    /// `<name .../>`
    Empty,
    /// `</name>`
    End,
    /// Character data between tags (raw, still escaped).
    Text,
    /// Comment, CDATA, PI, declaration or DOCTYPE.
    Other,
}

#[derive(Debug, Clone, Copy)]
pub struct Tok {
    pub kind: TokKind,
    /// Byte offset of the first byte of the token (`<` for tags).
    pub start: usize,
    /// Byte offset one past the last byte of the token (after `>`).
    pub end: usize,
    /// Span of the qualified element name (tags only).
    pub name: (usize, usize),
    /// Span of the raw attribute text (Start/Empty only).
    pub attrs: (usize, usize),
    /// For CDATA tokens: the span of the CDATA content.
    pub cdata: Option<(usize, usize)>,
}

impl Tok {
    pub fn qname<'a>(&self, buf: &'a [u8]) -> &'a [u8] {
        &buf[self.name.0..self.name.1]
    }
    pub fn local<'a>(&self, buf: &'a [u8]) -> &'a [u8] {
        local_name(self.qname(buf))
    }
    pub fn attrs<'a>(&self, buf: &'a [u8]) -> Attrs<'a> {
        Attrs { buf: &buf[self.attrs.0..self.attrs.1], pos: 0 }
    }
    pub fn attr<'a>(&self, buf: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
        self.attrs(buf).find(|(k, _)| *k == key).map(|(_, v)| v)
    }
}

pub fn local_name(q: &[u8]) -> &[u8] {
    match memchr(b':', q) {
        Some(i) => &q[i + 1..],
        None => q,
    }
}

/// The namespace prefix of a qualified name including the colon, e.g. `x:`.
pub fn prefix_of(q: &[u8]) -> &[u8] {
    match memchr(b':', q) {
        Some(i) => &q[..=i],
        None => &[],
    }
}

pub struct Tokenizer<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Tokenizer<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Tokenizer { buf, pos: 0 }
    }
    pub fn at(buf: &'a [u8], pos: usize) -> Self {
        Tokenizer { buf, pos }
    }
    pub fn position(&self) -> usize {
        self.pos
    }

    fn err(&self, msg: &str) -> Error {
        Error::Xml(format!("{msg} at byte {}", self.pos))
    }

    fn find(&self, from: usize, needle: &[u8]) -> Option<usize> {
        memchr::memmem::find(&self.buf[from..], needle).map(|i| from + i)
    }

    pub fn next_tok(&mut self) -> Result<Option<Tok>> {
        let buf = self.buf;
        let start = self.pos;
        if start >= buf.len() {
            return Ok(None);
        }
        if buf[start] != b'<' {
            let end = memchr(b'<', &buf[start..]).map(|i| start + i).unwrap_or(buf.len());
            self.pos = end;
            return Ok(Some(Tok { kind: TokKind::Text, start, end, name: (0, 0), attrs: (0, 0), cdata: None }));
        }
        let other = |end: usize, cdata| Tok { kind: TokKind::Other, start, end, name: (0, 0), attrs: (0, 0), cdata };
        let rest = &buf[start..];
        if rest.starts_with(b"<!--") {
            let e = self.find(start + 4, b"-->").ok_or_else(|| self.err("unterminated comment"))? + 3;
            self.pos = e;
            return Ok(Some(other(e, None)));
        }
        if rest.starts_with(b"<![CDATA[") {
            let c = start + 9;
            let e = self.find(c, b"]]>").ok_or_else(|| self.err("unterminated CDATA"))?;
            self.pos = e + 3;
            return Ok(Some(other(e + 3, Some((c, e)))));
        }
        if rest.starts_with(b"<?") {
            let e = self.find(start + 2, b"?>").ok_or_else(|| self.err("unterminated PI"))? + 2;
            self.pos = e;
            return Ok(Some(other(e, None)));
        }
        if rest.starts_with(b"<!") {
            // DOCTYPE (possibly with an internal subset in brackets).
            let mut i = start + 2;
            let mut depth = 0i32;
            while i < buf.len() {
                match buf[i] {
                    b'[' => depth += 1,
                    b']' => depth -= 1,
                    b'>' if depth <= 0 => break,
                    _ => {}
                }
                i += 1;
            }
            if i >= buf.len() {
                return Err(self.err("unterminated declaration"));
            }
            self.pos = i + 1;
            return Ok(Some(other(i + 1, None)));
        }
        let is_end = rest.len() > 1 && rest[1] == b'/';
        let name_start = start + if is_end { 2 } else { 1 };
        let mut i = name_start;
        while i < buf.len() && !matches!(buf[i], b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/') {
            i += 1;
        }
        let name = (name_start, i);
        if name.0 == name.1 {
            return Err(self.err("empty element name"));
        }
        // Scan to the closing '>' honouring quoted attribute values ('>' is legal inside them).
        let attrs_start = i;
        let mut quote = 0u8;
        while i < buf.len() {
            let b = buf[i];
            if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if b == b'"' || b == b'\'' {
                quote = b;
            } else if b == b'>' {
                break;
            }
            i += 1;
        }
        if i >= buf.len() {
            return Err(self.err("unterminated tag"));
        }
        let end = i + 1;
        self.pos = end;
        if is_end {
            return Ok(Some(Tok {
                kind: TokKind::End,
                start,
                end,
                name,
                attrs: (attrs_start, attrs_start),
                cdata: None,
            }));
        }
        let self_closing = i > attrs_start && buf[i - 1] == b'/';
        let attrs_end = if self_closing { i - 1 } else { i };
        Ok(Some(Tok {
            kind: if self_closing { TokKind::Empty } else { TokKind::Start },
            start,
            end,
            name,
            attrs: (attrs_start, attrs_end),
            cdata: None,
        }))
    }

    /// Skip to just past the end tag matching a Start token already consumed.
    /// Returns the start offset of the matching end tag.
    pub fn skip_to_end(&mut self) -> Result<usize> {
        let mut depth = 1usize;
        while let Some(t) = self.next_tok()? {
            match t.kind {
                TokKind::Start => depth += 1,
                TokKind::End => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(t.start);
                    }
                }
                _ => {}
            }
        }
        Err(self.err("unexpected end of document"))
    }
}

pub struct Attrs<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Iterator for Attrs<'a> {
    /// (qualified name, raw escaped value)
    type Item = (&'a [u8], &'a [u8]);
    fn next(&mut self) -> Option<Self::Item> {
        let b = self.buf;
        let mut i = self.pos;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        let ks = i;
        while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = &b[ks..i];
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'=') {
            i += 1;
        }
        if i >= b.len() {
            self.pos = i;
            return None;
        }
        let q = b[i];
        if q != b'"' && q != b'\'' {
            self.pos = b.len();
            return None;
        }
        let vs = i + 1;
        let ve = memchr(q, &b[vs..]).map(|x| vs + x).unwrap_or(b.len());
        self.pos = (ve + 1).min(b.len());
        Some((key, &b[vs..ve]))
    }
}

/// Unescape XML character data / attribute values.
pub fn unescape(raw: &[u8]) -> Cow<'_, str> {
    let s = String::from_utf8_lossy(raw);
    if memchr(b'&', raw).is_none() {
        return s;
    }
    let mut out = String::with_capacity(s.len());
    let mut rest: &str = &s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(semi) = after.find(';') {
            let ent = &after[..semi];
            let rep = match ent {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = rep {
                out.push(c);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Escape text for element content or a double-quoted attribute value.
pub fn escape(s: &str) -> Cow<'_, str> {
    if !s.bytes().any(|b| matches!(b, b'<' | b'>' | b'&' | b'"')) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    Cow::Owned(out)
}

/// Escape text for element content (quotes are left as-is, like Excel does).
pub fn escape_text(s: &str) -> Cow<'_, str> {
    if !s.bytes().any(|b| matches!(b, b'<' | b'>' | b'&')) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"))
}

/// Escape replacement text the way the original text was escaped: some
/// producers write `&apos;` / `&quot;` in element content, and keeping that
/// style keeps unchanged meaning byte-identical.
pub fn escape_text_like(s: &str, original_raw: &[u8]) -> String {
    let mut out = escape_text(s).into_owned();
    if memchr::memmem::find(original_raw, b"&apos;").is_some() {
        out = out.replace('\'', "&apos;");
    }
    if memchr::memmem::find(original_raw, b"&quot;").is_some() {
        out = out.replace('"', "&quot;");
    }
    out
}

/// Decode OOXML `ST_Xstring` escapes (`_x000D_`) produced by Excel for characters
/// that are not valid in XML.
pub fn decode_xstring(s: &str) -> Cow<'_, str> {
    if !s.contains("_x") {
        return Cow::Borrowed(s);
    }
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut last = 0;
    while i + 7 <= b.len() {
        if b[i] == b'_' && b[i + 1] == b'x' && b[i + 6] == b'_' && b[i + 2..i + 6].iter().all(|c| c.is_ascii_hexdigit())
        {
            let code = u32::from_str_radix(&s[i + 2..i + 6], 16).unwrap();
            if let Some(c) = char::from_u32(code) {
                out.push_str(&s[last..i]);
                out.push(c);
                i += 7;
                last = i;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    Cow::Owned(out)
}

/// Encode a string as `ST_Xstring`: control characters that XML 1.0 cannot carry
/// become `_xHHHH_`, and a literal `_xHHHH_` sequence is protected by escaping
/// its underscore, so that Excel reads back exactly the original text.
pub fn encode_xstring(s: &str) -> Cow<'_, str> {
    let needs = s.chars().any(|c| (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r')) || s.contains("_x");
    if !needs {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len() + 8);
    let b = s.as_bytes();
    for (i, c) in s.char_indices() {
        if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') {
            out.push_str(&format!("_x{:04X}_", c as u32));
        } else if c == '_'
            && i + 7 <= b.len()
            && b[i + 1] == b'x'
            && b[i + 6] == b'_'
            && b[i + 2..i + 6].iter().all(|c| c.is_ascii_hexdigit())
        {
            out.push_str("_x005F_");
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

/// Collect the text content of an element whose Start token was just consumed,
/// stopping at its matching end tag. Text inside child elements named in `skip`
/// (local names, e.g. `rPh` phonetic runs) is ignored.
pub fn collect_text(tz: &mut Tokenizer<'_>, buf: &[u8], skip: &[&[u8]]) -> Result<String> {
    let mut out = String::new();
    let mut depth = 1usize;
    let mut skip_depth: Option<usize> = None;
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start => {
                depth += 1;
                if skip_depth.is_none() && skip.contains(&t.local(buf)) {
                    skip_depth = Some(depth);
                }
            }
            TokKind::End => {
                if skip_depth == Some(depth) {
                    skip_depth = None;
                }
                depth -= 1;
                if depth == 0 {
                    return Ok(out);
                }
            }
            TokKind::Text if skip_depth.is_none() => out.push_str(&unescape(&buf[t.start..t.end])),
            TokKind::Other if skip_depth.is_none() => {
                if let Some((s, e)) = t.cdata {
                    out.push_str(&String::from_utf8_lossy(&buf[s..e]));
                }
            }
            _ => {}
        }
    }
    Err(Error::Xml("unexpected end of document in text".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_with_offsets() {
        let x = br#"<?xml version="1.0"?><a x="1>2" y='3'><b/>t&amp;u<!-- c --></a>"#;
        let mut tz = Tokenizer::new(x);
        let mut kinds = vec![];
        while let Some(t) = tz.next_tok().unwrap() {
            kinds.push(t.kind);
            if t.kind == TokKind::Start {
                assert_eq!(t.qname(x), b"a");
                assert_eq!(t.attr(x, b"x"), Some(&b"1>2"[..]));
                assert_eq!(t.attr(x, b"y"), Some(&b"3"[..]));
            }
        }
        use TokKind::*;
        assert_eq!(kinds, vec![Other, Start, Empty, Text, Other, End]);
    }

    #[test]
    fn unescapes() {
        assert_eq!(unescape(b"a&lt;b&amp;&#65;&#x42;&bogus;"), "a<b&AB&bogus;");
    }

    #[test]
    fn xstring_round_trip() {
        let s = "a\u{1}b_x0041_c";
        let enc = encode_xstring(s);
        assert_eq!(enc, "a_x0001_b_x005F_x0041_c");
        assert_eq!(decode_xstring(&enc), s);
    }
}
