//! OPC relationships (`_rels/*.rels`) and content types.

use crate::error::Result;
use crate::xml::{unescape, TokKind, Tokenizer};

pub const REL_OFFICE_DOCUMENT: &str = "officeDocument";
pub const REL_WORKSHEET: &str = "/worksheet";
pub const REL_SHARED_STRINGS: &str = "/sharedStrings";
pub const REL_CALC_CHAIN: &str = "/calcChain";

#[derive(Debug, Clone)]
pub struct Relationship {
    pub id: String,
    pub rel_type: String,
    pub target: String,
    pub external: bool,
    /// Byte span of the `<Relationship .../>` element in the rels part.
    pub span: (usize, usize),
}

pub fn parse_rels(xml: &[u8]) -> Result<Vec<Relationship>> {
    let mut out = vec![];
    let mut tz = Tokenizer::new(xml);
    while let Some(t) = tz.next_tok()? {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(xml) == b"Relationship" {
            let mut r = Relationship {
                id: String::new(),
                rel_type: String::new(),
                target: String::new(),
                external: false,
                span: (t.start, t.end),
            };
            for (k, v) in t.attrs(xml) {
                match k {
                    b"Id" => r.id = unescape(v).into_owned(),
                    b"Type" => r.rel_type = unescape(v).into_owned(),
                    b"Target" => r.target = unescape(v).into_owned(),
                    b"TargetMode" => r.external = v == b"External",
                    _ => {}
                }
            }
            if t.kind == TokKind::Start {
                r.span.1 = tz.skip_to_end().map(|_| tz.position())?;
            }
            out.push(r);
        }
    }
    Ok(out)
}

/// The rels part that belongs to `part` (`xl/workbook.xml` -> `xl/_rels/workbook.xml.rels`).
pub fn rels_path_for(part: &str) -> String {
    let part = part.trim_start_matches('/');
    match part.rfind('/') {
        Some(i) => format!("{}/_rels/{}.rels", &part[..i], &part[i + 1..]),
        None => format!("_rels/{part}.rels"),
    }
}

/// Resolve a relationship target relative to the source part.
pub fn resolve_target(source_part: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return normalize(abs);
    }
    let source = source_part.trim_start_matches('/');
    let base = match source.rfind('/') {
        Some(i) => &source[..i],
        None => "",
    };
    if base.is_empty() {
        normalize(target)
    } else {
        normalize(&format!("{base}/{target}"))
    }
}

fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = vec![];
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// Remove the elements at the given byte spans from an XML part.
pub fn remove_spans(xml: &[u8], spans: &[(usize, usize)]) -> Vec<u8> {
    let mut spans = spans.to_vec();
    spans.sort();
    let mut out = Vec::with_capacity(xml.len());
    let mut last = 0;
    for (s, e) in spans {
        if s < last {
            continue;
        }
        out.extend_from_slice(&xml[last..s]);
        last = e;
    }
    out.extend_from_slice(&xml[last..]);
    out
}

/// Find the span of the `<Override PartName="/name" .../>` element in
/// `[Content_Types].xml`.
pub fn find_override(ct: &[u8], part: &str) -> Result<Option<(usize, usize)>> {
    let want = format!("/{}", part.trim_start_matches('/'));
    let mut tz = Tokenizer::new(ct);
    while let Some(t) = tz.next_tok()? {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(ct) == b"Override" {
            if let Some(v) = t.attr(ct, b"PartName") {
                if unescape(v).eq_ignore_ascii_case(&want) {
                    let end = if t.kind == TokKind::Start {
                        tz.skip_to_end()?;
                        tz.position()
                    } else {
                        t.end
                    };
                    return Ok(Some((t.start, end)));
                }
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves() {
        assert_eq!(rels_path_for("xl/workbook.xml"), "xl/_rels/workbook.xml.rels");
        assert_eq!(rels_path_for("/x.xml"), "_rels/x.xml.rels");
        assert_eq!(resolve_target("xl/workbook.xml", "worksheets/sheet1.xml"), "xl/worksheets/sheet1.xml");
        assert_eq!(resolve_target("xl/workbook.xml", "/xl/worksheets/sheet1.xml"), "xl/worksheets/sheet1.xml");
        assert_eq!(resolve_target("xl/worksheets/sheet1.xml", "../drawings/d.xml"), "xl/drawings/d.xml");
        assert_eq!(resolve_target("", "xl/workbook.xml"), "xl/workbook.xml");
    }
}
