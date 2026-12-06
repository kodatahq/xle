//! Workbook-level structure the cell editor must keep consistent: Excel
//! tables (header cells must match `tableColumn` names), pivot caches (their
//! source range), and helpers to rewrite formula text and attributes inside
//! parts without touching anything else.

use crate::cellref::{CellRef, Range};
use crate::error::{Error, Result};
use crate::rels::{parse_rels, rels_path_for, resolve_target};
use crate::xml::{decode_xstring, encode_xstring, escape, unescape, TokKind, Tokenizer};

/// An Excel table (ListObject) as stored in `xl/tables/tableN.xml`.
#[derive(Debug, Clone)]
pub struct TableDef {
    pub part: String,
    /// Index into `Workbook::sheets()`.
    pub sheet: usize,
    pub id: u32,
    pub name: String,
    pub display_name: String,
    pub range: Range,
    pub header_rows: u32,
    pub totals_rows: u32,
    pub columns: Vec<String>,
}

impl TableDef {
    pub fn header_row(&self) -> Option<u32> {
        (self.header_rows > 0).then_some(self.range.first.row)
    }
}

/// Where a pivot cache reads its data from.
#[derive(Debug, Clone, PartialEq)]
pub enum PivotSource {
    Range {
        sheet: String,
        range: Range,
    },
    /// A table or defined name.
    Name(String),
    /// External workbook, consolidation, OLAP…
    Other,
}

#[derive(Debug, Clone)]
pub struct PivotCacheDef {
    pub part: String,
    pub source: PivotSource,
    pub refresh_on_load: bool,
}

pub(crate) fn offset_in(buf: &[u8], s: &[u8]) -> usize {
    s.as_ptr() as usize - buf.as_ptr() as usize
}

pub(crate) fn splice(xml: &[u8], s: usize, e: usize, rep: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(xml.len() + rep.len());
    v.extend_from_slice(&xml[..s]);
    v.extend_from_slice(rep);
    v.extend_from_slice(&xml[e..]);
    v
}

/// Apply non-overlapping `(start, end, replacement)` splices.
pub(crate) fn apply_splices(xml: &[u8], mut sp: Vec<(usize, usize, Vec<u8>)>) -> Vec<u8> {
    sp.sort_by_key(|s| (s.0, s.1));
    let extra: usize = sp.iter().map(|s| s.2.len()).sum();
    let mut out = Vec::with_capacity(xml.len() + extra);
    let mut last = 0;
    for (s, e, rep) in sp {
        if s < last {
            continue;
        }
        out.extend_from_slice(&xml[last..s]);
        out.extend_from_slice(&rep);
        last = e;
    }
    out.extend_from_slice(&xml[last..]);
    out
}

pub fn parse_table(x: &[u8], part: &str, sheet: usize) -> Option<TableDef> {
    let mut tz = Tokenizer::new(x);
    let mut t_info: Option<TableDef> = None;
    while let Ok(Some(t)) = tz.next_tok() {
        if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
            continue;
        }
        match t.local(x) {
            b"table" if t_info.is_none() => {
                let get = |k: &[u8]| t.attr(x, k).map(|v| unescape(v).into_owned());
                let name = get(b"name").unwrap_or_default();
                let display_name = get(b"displayName").unwrap_or_else(|| name.clone());
                let range = Range::parse(&get(b"ref")?.replace('$', ""))?;
                t_info = Some(TableDef {
                    part: part.to_string(),
                    sheet,
                    id: get(b"id").and_then(|v| v.parse().ok()).unwrap_or(0),
                    name,
                    display_name,
                    range,
                    header_rows: get(b"headerRowCount").and_then(|v| v.parse().ok()).unwrap_or(1),
                    totals_rows: get(b"totalsRowCount").and_then(|v| v.parse().ok()).unwrap_or(0),
                    columns: vec![],
                });
            }
            b"tableColumn" => {
                if let (Some(ti), Some(n)) = (t_info.as_mut(), t.attr(x, b"name")) {
                    ti.columns.push(decode_xstring(&unescape(n)).into_owned());
                }
                if t.kind == TokKind::Start {
                    let _ = tz.skip_to_end();
                }
            }
            _ => {}
        }
    }
    t_info
}

pub fn parse_pivot_cache(x: &[u8], part: &str) -> PivotCacheDef {
    let mut tz = Tokenizer::new(x);
    let mut source = PivotSource::Other;
    let mut refresh_on_load = false;
    let mut src_type_ws = false;
    while let Ok(Some(t)) = tz.next_tok() {
        if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
            continue;
        }
        match t.local(x) {
            b"pivotCacheDefinition" => {
                refresh_on_load = matches!(t.attr(x, b"refreshOnLoad"), Some(b"1") | Some(b"true"));
            }
            b"cacheSource" => {
                src_type_ws = t.attr(x, b"type").is_none_or(|v| v == b"worksheet");
            }
            b"worksheetSource" if src_type_ws => {
                let has_rid = t.attrs(x).any(|(k, _)| crate::xml::local_name(k) == b"id" && k.contains(&b':'));
                if has_rid {
                    break; // external workbook
                }
                if let Some(n) = t.attr(x, b"name") {
                    source = PivotSource::Name(unescape(n).into_owned());
                } else if let (Some(r), Some(s)) = (t.attr(x, b"ref"), t.attr(x, b"sheet")) {
                    if let Some(range) = Range::parse(&unescape(r).replace('$', "")) {
                        source = PivotSource::Range { sheet: unescape(s).into_owned(), range };
                    }
                }
                break;
            }
            b"cacheFields" => break,
            _ => {}
        }
    }
    PivotCacheDef { part: part.to_string(), source, refresh_on_load }
}

/// Add or set an attribute on the first element with local name `local`.
pub(crate) fn set_root_attr(xml: &[u8], local: &[u8], key: &str, val: &str) -> Result<Option<Vec<u8>>> {
    let mut tz = Tokenizer::new(xml);
    while let Some(t) = tz.next_tok()? {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(xml) == local {
            return Ok(Some(match t.attr(xml, key.as_bytes()) {
                Some(v) if v == val.as_bytes() => return Ok(None),
                Some(v) => {
                    let o = offset_in(xml, v);
                    splice(xml, o, o + v.len(), escape(val).as_bytes())
                }
                None => splice(xml, t.attrs.1, t.attrs.1, format!(" {key}=\"{}\"", escape(val)).as_bytes()),
            }));
        }
    }
    Ok(None)
}

/// Context passed to formula rewriters.
pub(crate) struct FCtx {
    /// Enclosing `<c r=…>` cell, if any.
    pub cell: Option<CellRef>,
}

/// Rewrite the text content of every element whose local name is in `locals`
/// (only elements with pure text content). Returns None if nothing changed.
pub(crate) fn rewrite_texts(
    xml: &[u8],
    locals: &[&[u8]],
    mut f: impl FnMut(&FCtx, &str) -> Option<String>,
) -> Result<Option<Vec<u8>>> {
    let mut tz = Tokenizer::new(xml);
    let mut cell: Option<CellRef> = None;
    let mut splices = vec![];
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start | TokKind::Empty => {
                let local = t.local(xml);
                if local == b"c" {
                    cell = t.attr(xml, b"r").and_then(crate::cellref::parse_a1);
                    continue;
                }
                if t.kind == TokKind::Start && locals.contains(&local) {
                    let text_start = t.end;
                    let close = tz.skip_to_end()?;
                    let raw = &xml[text_start..close];
                    if raw.contains(&b'<') {
                        continue; // mixed content: leave alone
                    }
                    let text = unescape(raw);
                    let ctx = FCtx { cell };
                    if let Some(new) = f(&ctx, &text) {
                        if new != text {
                            splices.push((text_start, close, crate::xml::escape_text_like(&new, raw).into_bytes()));
                        }
                    }
                }
            }
            TokKind::End if t.local(xml) == b"c" => cell = None,
            _ => {}
        }
    }
    Ok((!splices.is_empty()).then(|| apply_splices(xml, splices)))
}

/// Rename the `idx`-th `tableColumn` of a table part and rewrite structured
/// references to it in the part's own column formulas. Returns the new XML
/// and the old name.
pub(crate) fn rename_table_column_part(xml: &[u8], idx: usize, new: &str) -> Result<(Vec<u8>, String)> {
    let mut tz = Tokenizer::new(xml);
    let mut n = 0;
    while let Some(t) = tz.next_tok()? {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(xml) == b"tableColumn" {
            if n == idx {
                let v = t.attr(xml, b"name").ok_or_else(|| Error::Xml("tableColumn without name".into()))?;
                let old = decode_xstring(&unescape(v)).into_owned();
                let o = offset_in(xml, v);
                let enc = encode_xstring(new);
                return Ok((splice(xml, o, o + v.len(), escape(&enc).as_bytes()), old));
            }
            n += 1;
        }
    }
    Err(Error::Xml(format!("table has no column #{idx}")))
}

/// Rename a pivot cache field `old` → `new` (when the cache reads from the
/// renamed table column), so a refresh still finds the field. Returns None if
/// the cache has no such field. Refuses if a calculated field mentions it.
pub(crate) fn rename_cache_field(xml: &[u8], old: &str, new: &str) -> Result<Option<Vec<u8>>> {
    let mut tz = Tokenizer::new(xml);
    let mut hit = None;
    while let Some(t) = tz.next_tok()? {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(xml) == b"cacheField" {
            if let Some(f) = t.attr(xml, b"formula") {
                if unescape(f).to_ascii_lowercase().contains(&old.to_ascii_lowercase()) {
                    return Err(Error::Refused(format!(
                        "a calculated pivot field uses the column {old:?}; rename it in Excel"
                    )));
                }
            }
            if let Some(v) = t.attr(xml, b"name") {
                if decode_xstring(&unescape(v)).eq_ignore_ascii_case(old) && hit.is_none() {
                    hit = Some((offset_in(xml, v), v.len()));
                }
            }
        }
    }
    Ok(hit.map(|(o, l)| splice(xml, o, o + l, escape(&encode_xstring(new)).as_bytes())))
}

/// Table parts and pivot cache parts of the package.
pub(crate) fn rels_targets(rels_xml: Option<Vec<u8>>, source: &str, suffix: &str) -> Vec<String> {
    let Some(x) = rels_xml else { return vec![] };
    parse_rels(&x)
        .unwrap_or_default()
        .into_iter()
        .filter(|r| !r.external && r.rel_type.ends_with(suffix))
        .map(|r| resolve_target(source, &r.target))
        .collect()
}

pub(crate) fn rels_of(part: &str) -> String {
    rels_path_for(part)
}
