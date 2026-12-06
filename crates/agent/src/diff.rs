//! Before/after comparison that proves what did and did not change:
//! per-part byte identity of the zip entries, a cell-level diff of changed
//! worksheets, a check that everything in those worksheets other than the
//! changed cells is byte-identical, and a short excerpt for any other part.

use crate::meta::Meta;
use crate::util::{cell_brief, quote_sheet, truncate, R};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Cursor, Read};
use xle_core::{CellRef, SheetKind, Workbook};

struct Entry {
    name: String,
    crc: u32,
    raw: Vec<u8>,
}

type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

fn entries(bytes: &[u8]) -> R<(Zip<'_>, Vec<Entry>)> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut out = vec![];
    for i in 0..z.len() {
        let mut f = z.by_index_raw(i)?;
        let name = f.name()?.to_string();
        let mut raw = Vec::with_capacity(f.compressed_size() as usize);
        f.read_to_end(&mut raw)?;
        out.push(Entry { name, crc: f.crc32(), raw });
    }
    Ok((z, out))
}

fn content(z: &mut Zip<'_>, name: &str) -> R<Vec<u8>> {
    let mut f = z.by_name(name)?;
    let mut v = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut v)?;
    Ok(v)
}

/// Smallest differing window between two byte strings, with a little context.
fn excerpt(a: &[u8], b: &[u8]) -> Value {
    let p = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let max_q = a.len().min(b.len()) - p;
    let q = a.iter().rev().zip(b.iter().rev()).take(max_q).take_while(|(x, y)| x == y).count();
    // Back up to the start of the enclosing tag (bounded).
    let mut s = p;
    while s > 0 && p - s < 120 && a[s - 1] != b'<' {
        s -= 1;
    }
    s = s.saturating_sub(1);
    let mut e_off = 0;
    while e_off < q && e_off < 120 && a[a.len() - q + e_off] != b'>' {
        e_off += 1;
    }
    let e_off = (e_off + 1).min(q);
    let show = |x: &[u8], end: usize| truncate(&String::from_utf8_lossy(&x[s..end]), 300);
    json!({
        "at_byte": p,
        "before": show(a, a.len() - q + e_off),
        "after": show(b, b.len() - q + e_off),
    })
}

fn remove_spans(xml: &[u8], mut spans: Vec<(usize, usize)>) -> Vec<u8> {
    spans.sort();
    let mut out = Vec::with_capacity(xml.len());
    let mut pos = 0;
    for (s, e) in spans {
        if s >= pos {
            out.extend_from_slice(&xml[pos..s]);
            pos = e;
        }
    }
    out.extend_from_slice(&xml[pos..]);
    out
}

/// Rewrite `<row …></row>` with no content as `<row …/>`.
fn collapse_empty_rows(xml: &[u8]) -> Vec<u8> {
    use xle_core::xml::{TokKind, Tokenizer};
    let mut out = Vec::with_capacity(xml.len());
    let mut pos = 0;
    let mut tz = Tokenizer::new(xml);
    let mut pending: Option<usize> = None; // end of an open <row> tag
    while let Ok(Some(t)) = tz.next_tok() {
        match (t.kind, pending) {
            (TokKind::End, Some(e)) if t.local(xml) == b"row" => {
                out.extend_from_slice(&xml[pos..e - 1]);
                out.extend_from_slice(b"/>");
                pos = t.end;
                pending = None;
            }
            (TokKind::Start, _) if t.local(xml) == b"row" => pending = Some(t.end),
            _ => pending = None,
        }
    }
    out.extend_from_slice(&xml[pos..]);
    out
}

/// Span of the `ref` attribute value of `<dimension>`.
fn dimension_span(xml: &[u8]) -> Option<(usize, usize)> {
    use xle_core::xml::{TokKind, Tokenizer};
    let mut tz = Tokenizer::new(xml);
    while let Ok(Some(t)) = tz.next_tok() {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) {
            match t.local(xml) {
                b"dimension" => {
                    let v = t.attr(xml, b"ref")?;
                    let o = v.as_ptr() as usize - xml.as_ptr() as usize;
                    return Some((o, o + v.len()));
                }
                b"sheetData" => return None,
                _ => {}
            }
        }
    }
    None
}

/// Spans of `<row r="N">…</row>` elements for the given row numbers.
fn row_spans(xml: &[u8], rows: &BTreeSet<u32>) -> Vec<(usize, usize)> {
    use xle_core::xml::{TokKind, Tokenizer};
    let mut out = vec![];
    let mut tz = Tokenizer::new(xml);
    while let Ok(Some(t)) = tz.next_tok() {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(xml) == b"row" {
            let r = t.attr(xml, b"r").and_then(|v| std::str::from_utf8(v).ok()?.parse::<u32>().ok());
            let end = if t.kind == TokKind::Start {
                if tz.skip_to_end().is_err() {
                    break;
                }
                tz.position()
            } else {
                t.end
            };
            if r.is_some_and(|r| rows.contains(&r)) {
                out.push((t.start, end));
            }
        }
    }
    out
}

fn note_for(part: &str, ex: &Value) -> Option<&'static str> {
    let lp = part.to_ascii_lowercase();
    let after = ex["after"].as_str().unwrap_or("");
    let before = ex["before"].as_str().unwrap_or("");
    if lp.ends_with("workbook.xml") && after.contains("fullCalcOnLoad") && !before.contains("fullCalcOnLoad") {
        return Some("recalc-on-open flag set so Excel refreshes formula results (expected)");
    }
    if (lp == "[content_types].xml" || lp.ends_with(".rels"))
        && before.to_ascii_lowercase().contains("calcchain")
        && !after.to_ascii_lowercase().contains("calcchain")
    {
        return Some("reference to the dropped calcChain removed (expected)");
    }
    None
}

/// Remove the given attributes (local element name, attribute name) and the
/// text of the given elements (attribute `None`), so two parts can be compared
/// modulo expected bookkeeping.
fn masked(xml: &[u8], rules: &[(&[u8], Option<&[u8]>)]) -> Vec<u8> {
    use xle_core::xml::{TokKind, Tokenizer};
    let mut cut: Vec<(usize, usize)> = vec![];
    let mut tz = Tokenizer::new(xml);
    while let Ok(Some(t)) = tz.next_tok() {
        if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
            continue;
        }
        let local = t.local(xml);
        for (l, a) in rules {
            if *l != local {
                continue;
            }
            match a {
                Some(attr) => {
                    if let Some(v) = t.attr(xml, attr) {
                        let o = v.as_ptr() as usize - xml.as_ptr() as usize;
                        let mut ks = o.saturating_sub(2);
                        while ks > t.attrs.0 && !xml[ks - 1].is_ascii_whitespace() {
                            ks -= 1;
                        }
                        let ks = ks.saturating_sub(1).max(t.attrs.0);
                        cut.push((ks, (o + v.len() + 1).min(xml.len())));
                    }
                }
                None if t.kind == TokKind::Start => {
                    let s0 = t.end;
                    if let Ok(e) = tz.skip_to_end() {
                        cut.push((s0, e));
                    }
                }
                None => {}
            }
        }
    }
    remove_spans(xml, cut)
}

/// Row tags without `hidden`, `ht` and `customHeight`, and rows that hold no cells dropped.
fn mask_row_layout(xml: &[u8]) -> Vec<u8> {
    use xle_core::xml::{TokKind, Tokenizer};
    let mut out = Vec::with_capacity(xml.len());
    let mut last = 0;
    let mut tz = Tokenizer::new(xml);
    while let Ok(Some(t)) = tz.next_tok() {
        if !matches!(t.kind, TokKind::Start | TokKind::Empty) || t.local(xml) != b"row" {
            continue;
        }
        out.extend_from_slice(&xml[last..t.start]);
        if t.kind == TokKind::Empty {
            last = t.end; // a row with no cells
            continue;
        }
        let inner = t.end;
        let Ok(close) = tz.skip_to_end() else { return xml.to_vec() };
        let end = tz.position();
        if xml[inner..close].iter().all(|b| b.is_ascii_whitespace()) {
            last = end;
            continue;
        }
        let mut tag = String::from_utf8_lossy(&xml[t.start..t.end]).into_owned();
        for k in ["hidden", "ht", "customHeight"] {
            let pat = format!(" {k}=\"");
            if let Some(i) = tag.find(&pat) {
                let vs = i + pat.len();
                let ve = vs + tag[vs..].find('"').unwrap_or(0);
                tag.replace_range(i..ve + 1, "");
            }
        }
        out.extend_from_slice(tag.as_bytes());
        out.extend_from_slice(&xml[t.end..end]);
        last = end;
    }
    out.extend_from_slice(&xml[last..]);
    out
}

/// The workbook part where only sheet visibility (`<sheet state>`) and the active / first tab
/// (`<workbookView activeTab firstSheet>`) changed, when the write said so ("sheetState").
fn sheet_state_note(part: &str, ca: &[u8], cb: &[u8], allow: &[String]) -> Option<String> {
    if !allow.iter().any(|x| x == "sheetState") || !part.to_ascii_lowercase().ends_with("workbook.xml") {
        return None;
    }
    let rules: &[(&[u8], Option<&[u8]>)] =
        &[(b"sheet", Some(b"state")), (b"workbookView", Some(b"activeTab")), (b"workbookView", Some(b"firstSheet"))];
    (masked(ca, rules) == masked(cb, rules)).then(|| "sheet visibility / active tab changed (expected)".to_string())
}

/// `<sheetData></sheetData>` (any prefix) as `<sheetData/>`.
fn collapse_empty_sheet_data(xml: &[u8]) -> Vec<u8> {
    use xle_core::xml::{TokKind, Tokenizer};
    let mut tz = Tokenizer::new(xml);
    let mut open: Option<(usize, usize)> = None;
    while let Ok(Some(t)) = tz.next_tok() {
        match t.kind {
            TokKind::Start if t.local(xml) == b"sheetData" => open = Some((t.start, t.end)),
            TokKind::End if t.local(xml) == b"sheetData" => {
                if let Some((s0, e0)) = open.filter(|(_, e0)| *e0 == t.start) {
                    let mut out = xml[..e0 - 1].to_vec();
                    out.extend_from_slice(b"/>");
                    out.extend_from_slice(&xml[t.end..]);
                    let _ = s0;
                    return out;
                }
                return xml.to_vec();
            }
            TokKind::Start | TokKind::Empty | TokKind::End if open.is_some() => return xml.to_vec(),
            _ => {}
        }
    }
    xml.to_vec()
}

/// Worksheet children that hold sheet settings rather than cells.
const SETTINGS: &[&[u8]] = &[
    b"sheetPr",
    b"sheetViews",
    b"sheetFormatPr",
    b"cols",
    b"sheetProtection",
    b"autoFilter",
    b"mergeCells",
    b"conditionalFormatting",
    b"dataValidations",
    b"hyperlinks",
    b"printOptions",
    b"pageMargins",
    b"pageSetup",
    b"headerFooter",
    b"drawing",
    b"legacyDrawing",
    b"tableParts",
];

fn children_bytes(xml: &[u8], local: &[u8]) -> Vec<u8> {
    let Ok((_, kids, _)) = xle_core::layout::root_children(xml) else { return xml.to_vec() };
    kids.iter().filter(|k| k.local == local).flat_map(|k| xml[k.start..k.end].to_vec()).collect()
}

fn drop_children(xml: &[u8], names: &[&[u8]]) -> Vec<u8> {
    let Ok((_, kids, _)) = xle_core::layout::root_children(xml) else { return xml.to_vec() };
    remove_spans(xml, kids.iter().filter(|k| names.contains(&k.local.as_slice())).map(|k| (k.start, k.end)).collect())
}

/// Settings elements that differ between two worksheet parts, each with a short description.
fn settings_changes(a: &[u8], b: &[u8]) -> Vec<(Vec<u8>, String)> {
    let mut out = vec![];
    for name in SETTINGS {
        let (x, y) = (children_bytes(a, name), children_bytes(b, name));
        if x == y {
            continue;
        }
        let d = describe_setting(name, &x, &y);
        out.push((name.to_vec(), d));
    }
    out
}

/// A settings change that only adds (a rule, a merge, a link, panes frozen where there were
/// none, widths for columns that had the default): described, not flagged. Changes to what was
/// there before are flagged.
fn additive_setting(name: &[u8], x: &[u8], y: &[u8]) -> bool {
    const ADDABLE: &[&[u8]] = &[
        b"sheetViews",
        b"cols",
        b"conditionalFormatting",
        b"dataValidations",
        b"mergeCells",
        b"hyperlinks",
        b"drawing",
        b"legacyDrawing",
        b"tableParts",
    ];
    if !ADDABLE.contains(&name) {
        return false; // protection, filters, page setup…: always flagged
    }
    if x.is_empty() {
        return true;
    }
    let unit: &[u8] = match name {
        b"conditionalFormatting" => b"conditionalFormatting",
        b"dataValidations" => b"dataValidation",
        b"mergeCells" => b"mergeCell",
        b"hyperlinks" => b"hyperlink",
        b"tableParts" => b"tablePart",
        b"cols" => {
            use xle_core::layout::col_widths;
            // Every column that had a width or was hidden keeps it.
            let per = |v: &[(u32, u32, Option<f64>, bool)]| {
                let mut m = BTreeMap::new();
                for (a0, b0, w, h) in v {
                    for c in *a0..=(*b0).min(*a0 + 16_383) {
                        m.insert(c, (*w, *h));
                    }
                }
                m
            };
            let (pa, pb) = (per(&col_widths(x)), per(&col_widths(y)));
            return pa.iter().all(|(c, v)| pb.get(c) == Some(v) || (v.0.is_none() && !v.1));
        }
        b"sheetViews" => {
            let s = String::from_utf8_lossy(x);
            // Panes frozen on a sheet that had no panes; the rest of the view as it was.
            if s.contains("<pane") || s.contains(":pane") {
                return false;
            }
            let strip = |v: &[u8]| {
                drop_elements(&drop_elements(v, b"pane", b"state", |_| true), b"selection", b"sqref", |_| true)
            };
            let (a2, b2) = (strip(x), strip(y));
            let tag = |v: &[u8]| {
                let t = String::from_utf8_lossy(v).into_owned();
                t.split('>').next().unwrap_or("").to_string()
            };
            return tag(&a2) == tag(&b2);
        }
        _ => return false,
    };
    use xle_core::xml::{TokKind, Tokenizer};
    let mut tz = Tokenizer::new(x);
    while let Ok(Some(t)) = tz.next_tok() {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(x) == unit {
            let end =
                if t.kind == TokKind::Start { tz.skip_to_end().map(|_| tz.position()).unwrap_or(t.end) } else { t.end };
            if memchr::memmem::find(y, &x[t.start..end]).is_none() {
                return false;
            }
        }
    }
    true
}

fn describe_setting(name: &[u8], x: &[u8], y: &[u8]) -> String {
    use xle_core::layout::{col_widths, merged_ranges};
    match name {
        b"mergeCells" => {
            let (ma, mb) = (merged_ranges(x), merged_ranges(y));
            let added: Vec<String> = mb.iter().filter(|r| !ma.contains(r)).map(|r| r.to_a1()).collect();
            let gone: Vec<String> = ma.iter().filter(|r| !mb.contains(r)).map(|r| r.to_a1()).collect();
            let mut p = vec![];
            if !added.is_empty() {
                p.push(format!("merged {}", added.join(", ")));
            }
            if !gone.is_empty() {
                p.push(format!("unmerged {}", gone.join(", ")));
            }
            format!("merged cells: {}", if p.is_empty() { "re-encoded".into() } else { p.join("; ") })
        }
        b"cols" => {
            let per = |v: &[(u32, u32, Option<f64>, bool)]| {
                let mut m = BTreeMap::new();
                for (a0, b0, w, h) in v {
                    for c in *a0..=(*b0).min(*a0 + 16_383) {
                        m.insert(c, (*w, *h));
                    }
                }
                m
            };
            let (pa, pb) = (per(&col_widths(x)), per(&col_widths(y)));
            let cols: BTreeSet<u32> = pa.keys().chain(pb.keys()).copied().collect();
            let mut changed: Vec<String> = vec![];
            for c in cols {
                let (ca, cb) = (pa.get(&c).copied(), pb.get(&c).copied());
                if ca != cb {
                    let l = xle_core::cellref::col_to_letters(c);
                    let w = |v: Option<(Option<f64>, bool)>| match v {
                        Some((_, true)) => "hidden".to_string(),
                        Some((Some(w), false)) => format!("{}", (w * 100.0).round() / 100.0),
                        _ => "default".to_string(),
                    };
                    changed.push(format!("{l} {}→{}", w(ca), w(cb)));
                }
            }
            let n = changed.len();
            changed.truncate(12);
            let more = if n > 12 { format!(" …{} more", n - 12) } else { String::new() };
            format!(
                "column widths: {}{more}",
                if changed.is_empty() { "re-encoded".into() } else { changed.join(", ") }
            )
        }
        b"sheetViews" => {
            let pane = |v: &[u8]| -> String {
                let s = String::from_utf8_lossy(v);
                if !s.contains("state=\"frozen\"") {
                    return "none".into();
                }
                s.split("topLeftCell=\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or("?").to_string()
            };
            let (pa, pb) = (pane(x), pane(y));
            if pa != pb {
                format!("frozen panes: {pa} → {pb}")
            } else {
                "sheet view changed".into()
            }
        }
        other => {
            let count = |v: &[u8], el: &[u8]| crate::util::count_tag(v, el);
            let what = String::from_utf8_lossy(other).into_owned();
            match other {
                b"conditionalFormatting" => {
                    let (a, b) = (count(x, b"cfRule"), count(y, b"cfRule"));
                    match moved_ranges(x, y, b"conditionalFormatting") {
                        Some(m) if a == b => format!("conditional formats: same {a} rule(s), ranges {m}"),
                        _ => format!("conditional formats: {a} → {b} rule(s)"),
                    }
                }
                b"dataValidations" => {
                    let (a, b) = (count(x, b"dataValidation"), count(y, b"dataValidation"));
                    match moved_ranges(x, y, b"dataValidation") {
                        Some(m) if a == b => format!("data validation: same {a} rule(s), ranges {m}"),
                        _ => format!("data validation: {a} → {b} rule(s)"),
                    }
                }
                b"drawing" if x.is_empty() => "drawing added (charts/images)".into(),
                b"legacyDrawing" if x.is_empty() => "notes drawing added (<legacyDrawing>)".into(),
                b"tableParts" => format!("tables: {} → {}", count(x, b"tablePart"), count(y, b"tablePart")),
                _ => format!("<{what}> changed"),
            }
        }
    }
}

/// The `sqref`s of `el` elements that differ between `x` and `y`, in order
/// ("G2:G11 → G2:G12, E2:E11 → E2:E12"), when there are as many on both sides.
fn moved_ranges(x: &[u8], y: &[u8], el: &[u8]) -> Option<String> {
    use xle_core::xml::{unescape, TokKind, Tokenizer};
    let refs = |v: &[u8]| -> Vec<String> {
        let mut out = vec![];
        let mut tz = Tokenizer::new(v);
        while let Ok(Some(t)) = tz.next_tok() {
            if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(v) == el {
                out.push(t.attr(v, b"sqref").map(|s| unescape(s).into_owned()).unwrap_or_default());
            }
        }
        out
    };
    let (a, b) = (refs(x), refs(y));
    if a.len() != b.len() {
        return None;
    }
    let l: Vec<String> = a.iter().zip(&b).filter(|(p, q)| p != q).map(|(p, q)| format!("{p} → {q}")).collect();
    (!l.is_empty()).then(|| l.join(", "))
}

/// What a structural edit is expected to change outside worksheets.
struct Expect {
    /// Lower-cased names of parts that were added on purpose (new sheets and their parts).
    added: BTreeSet<String>,
    /// Lower-cased names of sheets that exist only in the after file.
    new_sheets: BTreeSet<String>,
    /// Lower-cased sheet name -> index in the before file.
    before_index: HashMap<String, usize>,
}

/// Drop elements `local` whose attribute `attr` satisfies `pred`.
fn drop_elements(xml: &[u8], local: &[u8], attr: &[u8], pred: impl Fn(&str) -> bool) -> Vec<u8> {
    use xle_core::xml::{unescape, TokKind, Tokenizer};
    let mut cut = vec![];
    let mut tz = Tokenizer::new(xml);
    while let Ok(Some(t)) = tz.next_tok() {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(xml) == local {
            let end =
                if t.kind == TokKind::Start { tz.skip_to_end().map(|_| tz.position()).unwrap_or(t.end) } else { t.end };
            if t.attr(xml, attr).is_some_and(|v| pred(&unescape(v))) {
                cut.push((t.start, end));
            }
        }
    }
    remove_spans(xml, cut)
}

/// workbook.xml with new sheets and their names removed and sheet positions
/// mapped to the before file, so inserting a sheet compares equal.
fn norm_workbook(xml: &[u8], names: &[String], ex: &Expect) -> Vec<u8> {
    use xle_core::xml::{TokKind, Tokenizer};
    let mut x = drop_elements(xml, b"sheet", b"name", |n| ex.new_sheets.contains(&n.to_lowercase()));
    let idx_of = |v: &[u8]| std::str::from_utf8(v).ok()?.parse::<usize>().ok();
    let map = |n: usize| names.get(n).and_then(|s| ex.before_index.get(&s.to_lowercase()).copied());
    x = drop_elements(&x, b"definedName", b"localSheetId", |v| {
        v.parse::<usize>().ok().and_then(|n| names.get(n)).is_some_and(|s| ex.new_sheets.contains(&s.to_lowercase()))
    });
    let mut cut: Vec<(usize, usize, Vec<u8>)> = vec![];
    let mut tz = Tokenizer::new(&x);
    while let Ok(Some(t)) = tz.next_tok() {
        if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
            continue;
        }
        let keys: &[&[u8]] = match t.local(&x) {
            b"definedName" => &[b"localSheetId"],
            b"workbookView" => &[b"activeTab", b"firstSheet"],
            _ => continue,
        };
        for k in keys {
            if let Some(v) = t.attr(&x, k) {
                if let Some(m) = idx_of(v).and_then(map) {
                    let o = v.as_ptr() as usize - x.as_ptr() as usize;
                    cut.push((o, o + v.len(), m.to_string().into_bytes()));
                }
            }
        }
    }
    cut.sort_by_key(|c| c.0);
    let mut out = Vec::with_capacity(x.len());
    let mut last = 0;
    for (s0, e0, rep) in cut {
        out.extend_from_slice(&x[last..s0]);
        out.extend_from_slice(&rep);
        last = e0;
    }
    out.extend_from_slice(&x[last..]);
    let m = masked(&out, &[(b"calcPr", Some(b"fullCalcOnLoad"))]);
    // A <calcPr/> added only to carry the flag is bookkeeping too.
    let mut cut = vec![];
    let mut tz = Tokenizer::new(&m);
    while let Ok(Some(t)) = tz.next_tok() {
        if t.kind == TokKind::Empty
            && t.local(&m) == b"calcPr"
            && m[t.attrs.0..t.attrs.1].iter().all(|c| c.is_ascii_whitespace())
        {
            cut.push((t.start, t.end));
        }
    }
    remove_spans(&m, cut)
}

/// Is the change to this non-worksheet part fully explained by the structural
/// edits (sheet added, calcChain dropped, recalc flag)?
fn structural_note(
    part: &str,
    ca: &[u8],
    cb: &[u8],
    ex: &Expect,
    names_a: &[String],
    names_b: &[String],
    allow: &[String],
) -> Option<String> {
    let lp = part.to_ascii_lowercase();
    let is_added_or_cc = |p: &str| {
        let l = p.trim_start_matches('/').to_lowercase();
        ex.added.contains(&l) || l.ends_with("calcchain.xml")
    };
    if lp == "[content_types].xml" {
        let f = |x: &[u8]| drop_elements(x, b"Override", b"PartName", |p| is_added_or_cc(p));
        // A <Default Extension> added for the extension of an added part (vml, png, …).
        let exts_a: BTreeSet<String> = defaults(ca);
        let new_ext = |e: &str| {
            let e = e.to_ascii_lowercase();
            !exts_a.contains(&e) && ex.added.iter().any(|p| p.ends_with(&format!(".{e}")))
        };
        let fb = drop_elements(&f(cb), b"Default", b"Extension", new_ext);
        return (f(ca) == fb).then(|| "content types for the added parts (expected)".to_string());
    }
    if lp.ends_with(".rels") {
        let src = lp.replace("_rels/", "").trim_end_matches(".rels").to_string();
        let f = |x: &[u8]| {
            drop_elements(x, b"Relationship", b"Target", |t| is_added_or_cc(&xle_core::rels::resolve_target(&src, t)))
        };
        if f(ca) == f(cb) {
            return Some("relationships to the added parts (expected)".to_string());
        }
        // Links added on the same sheet as a picture or notes: their entries too.
        if allow.iter().any(|x| x == "hyperlinks") && strip_hyperlink_rels(&f(ca)) == strip_hyperlink_rels(&f(cb)) {
            return Some("relationships to the added parts and hyperlink entries (expected)".to_string());
        }
        return None;
    }
    if lp.ends_with("workbook.xml") && !ex.new_sheets.is_empty() {
        return (norm_workbook(ca, names_a, ex) == norm_workbook(cb, names_b, ex))
            .then(|| "new sheet(s) registered (expected)".to_string());
    }
    None
}

/// Lower-cased extensions with a `<Default>` content type.
fn defaults(x: &[u8]) -> BTreeSet<String> {
    use xle_core::xml::{unescape, TokKind, Tokenizer};
    let mut out = BTreeSet::new();
    let mut tz = Tokenizer::new(x);
    while let Ok(Some(t)) = tz.next_tok() {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(x) == b"Default" {
            if let Some(v) = t.attr(x, b"Extension") {
                out.insert(unescape(v).to_ascii_lowercase());
            }
        }
    }
    out
}

/// Explain an expected change to a non-worksheet part, or None.
fn semantic_note(part: &str, ca: &[u8], cb: &[u8], after: &mut Workbook) -> Option<String> {
    let lp = part.to_ascii_lowercase();
    if lp.ends_with("styles.xml") {
        let added = xle_core::styles::appended_only(ca, cb)?;
        let l: Vec<String> = added.iter().map(|(k, n)| format!("{k} +{n}")).collect();
        return Some(format!("style records appended ({}); existing styles unchanged (expected)", l.join(", ")));
    }
    if lp.contains("pivotcachedefinition") {
        let rules: &[(&[u8], Option<&[u8]>)] =
            &[(b"pivotCacheDefinition", Some(b"refreshOnLoad")), (b"cacheField", Some(b"name"))];
        if masked(ca, rules) == masked(cb, rules) {
            let flag = |x: &[u8]| xle_core::structure::parse_pivot_cache(x, part).refresh_on_load;
            let mut why = vec![];
            if flag(cb) && !flag(ca) {
                why.push("set to refresh when opened because its source cells changed");
            }
            if masked(ca, &rules[..1]) != masked(cb, &rules[..1]) {
                why.push("field renamed along with its table column");
            }
            return Some(format!("pivot cache {} (expected)", why.join("; ")));
        }
    }
    if lp.contains("tables/table") {
        if let Some(n) = table_grown_note(part, ca, cb) {
            return Some(n);
        }
        let rules: &[(&[u8], Option<&[u8]>)] =
            &[(b"tableColumn", Some(b"name")), (b"calculatedColumnFormula", None), (b"totalsRowFormula", None)];
        if masked(ca, rules) == masked(cb, rules) {
            let t = after.tables().ok()?.into_iter().find(|t| t.part.eq_ignore_ascii_case(part))?;
            let hr = t.header_row()?;
            let sheet = after.sheets()[t.sheet].name.clone();
            for (i, name) in t.columns.iter().enumerate() {
                let a1 = CellRef { row: hr, col: t.range.first.col + i as u32 }.to_a1();
                let c = after.get_cell(&sheet, &a1).ok()?;
                let text = match c.value {
                    xle_core::CellValue::String(s) => s,
                    xle_core::CellValue::Number(n) => crate::util::num(n).to_string(),
                    _ => return None,
                };
                if text != *name {
                    return None;
                }
            }
            return Some(format!(
                "table {}: column names updated to match its header cells (expected)",
                t.display_name
            ));
        }
    }
    None
}

/// workbook.xml split into (everything outside `<definedNames>` and `<calcPr>`, name -> text).
fn split_names(x: &[u8]) -> Option<(Vec<u8>, BTreeMap<String, String>)> {
    use xle_core::xml::{unescape, TokKind, Tokenizer};
    let mut rest = vec![];
    let mut names = BTreeMap::new();
    let mut tz = Tokenizer::new(x);
    let mut last = 0;
    while let Some(t) = tz.next_tok().ok()? {
        match (t.kind, t.local(x)) {
            (TokKind::Start, b"definedNames") => {
                rest.extend_from_slice(&x[last..t.start]);
                let mut inner = Tokenizer::at(x, t.end);
                loop {
                    let u = inner.next_tok().ok()??;
                    if u.kind == TokKind::End && u.local(x) == b"definedNames" {
                        last = u.end;
                        break;
                    }
                    if u.kind == TokKind::Start && u.local(x) == b"definedName" {
                        let n = u.attr(x, b"name").map(|v| unescape(v).into_owned()).unwrap_or_default();
                        let l = u.attr(x, b"localSheetId").map(|v| String::from_utf8_lossy(v).into_owned());
                        let s0 = u.end;
                        let e0 = inner.skip_to_end().ok()?;
                        let key = match l {
                            Some(l) => format!("{n} (sheet {l})"),
                            None => n,
                        };
                        names.insert(key, unescape(&x[s0..e0]).into_owned());
                    }
                }
                tz = Tokenizer::at(x, last);
            }
            (TokKind::Empty, b"definedNames") | (TokKind::Empty, b"calcPr") | (TokKind::Start, b"calcPr") => {
                rest.extend_from_slice(&x[last..t.start]);
                last = t.end;
            }
            _ => {}
        }
    }
    rest.extend_from_slice(&x[last..]);
    Some((rest, names))
}

/// workbook.xml where the only differences are sheets added (new `<sheet>` entries), defined
/// names added, and the recalc flag; names changed or removed count only when the write said
/// so (`allow` holds "definedNames"). Describes what was added.
fn workbook_note(
    part: &str,
    ca: &[u8],
    cb: &[u8],
    ex: &Expect,
    names: (&[String], &[String]),
    allow: &[String],
) -> Option<String> {
    if !part.to_ascii_lowercase().ends_with("workbook.xml") {
        return None;
    }
    let (ra, na) = split_names(&norm_workbook(ca, names.0, ex))?;
    let (rb, nb) = split_names(&norm_workbook(cb, names.1, ex))?;
    if ra != rb {
        return None;
    }
    let mut added = vec![];
    let mut other = vec![];
    for (k, v) in &nb {
        match na.get(k) {
            None => added.push(k.clone()),
            Some(o) if o != v => other.push(format!("{k} changed")),
            _ => {}
        }
    }
    for k in na.keys().filter(|k| !nb.contains_key(*k)) {
        other.push(format!("{k} removed"));
    }
    if !other.is_empty() && !allow.iter().any(|x| x == "definedNames") {
        return None;
    }
    let mut what = vec![];
    let mut new: Vec<&String> = names.1.iter().filter(|n| ex.new_sheets.contains(&n.to_lowercase())).collect();
    new.dedup();
    if !new.is_empty() {
        what.push(format!(
            "added sheet{} {}",
            if new.len() > 1 { "s" } else { "" },
            new.iter().map(|n| quote_sheet(n)).collect::<Vec<_>>().join(", ")
        ));
    }
    if !added.is_empty() {
        what.push(format!("added name{} {}", if added.len() > 1 { "s" } else { "" }, added.join(", ")));
    }
    if !other.is_empty() {
        what.push(format!("defined names: {}", other.join(", ")));
    }
    if what.is_empty() {
        return None;
    }
    Some(format!("{} (expected)", what.join("; ")))
}

/// A table that only grew (Excel's auto-expansion, or rows/columns added to it): same top-left
/// corner, larger `ref`, autoFilter following it, new columns appended after the old ones.
fn table_grown_note(part: &str, ca: &[u8], cb: &[u8]) -> Option<String> {
    let ta = xle_core::structure::parse_table(ca, part, 0)?;
    let tb = xle_core::structure::parse_table(cb, part, 0)?;
    let (ra, rb) = (ta.range, tb.range);
    if ra == rb || rb.first != ra.first || rb.last.row < ra.last.row || rb.last.col < ra.last.col {
        return None;
    }
    if tb.columns.len() < ta.columns.len() || tb.columns[..ta.columns.len()] != ta.columns[..] {
        return None;
    }
    let ids = |x: &[u8]| -> BTreeSet<String> {
        use xle_core::xml::{TokKind, Tokenizer};
        let mut out = BTreeSet::new();
        let mut tz = Tokenizer::new(x);
        while let Ok(Some(t)) = tz.next_tok() {
            if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(x) == b"tableColumn" {
                out.insert(String::from_utf8_lossy(t.attr(x, b"id").unwrap_or_default()).into_owned());
            }
        }
        out
    };
    let old = ids(ca);
    let rules: &[(&[u8], Option<&[u8]>)] =
        &[(b"table", Some(b"ref")), (b"autoFilter", Some(b"ref")), (b"tableColumns", Some(b"count"))];
    let nb = drop_elements(cb, b"tableColumn", b"id", |v| !old.contains(v));
    if masked(ca, rules) != masked(&nb, rules) {
        return None;
    }
    let mut what = vec![];
    let cols = &tb.columns[ta.columns.len()..];
    if !cols.is_empty() {
        what.push(format!(
            "column{} {} added",
            if cols.len() > 1 { "s" } else { "" },
            cols.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>().join(", ")
        ));
    }
    if rb.last.row > ra.last.row {
        what.push(format!("{} row(s) added", rb.last.row - ra.last.row));
    }
    Some(format!("table {} grew {} → {} ({}) (expected)", tb.display_name, ra.to_a1(), rb.to_a1(), what.join(", ")))
}

/// The workbook part where only defined names changed (and the recalc flag in `<calcPr>`), when
/// the write said so (`allow` holds "definedNames").
fn names_note(part: &str, ca: &[u8], cb: &[u8], allow: &[String]) -> Option<String> {
    if !allow.iter().any(|x| x == "definedNames") || !part.to_ascii_lowercase().ends_with("workbook.xml") {
        return None;
    }
    let (ra, na) = split_names(ca)?;
    let (rb, nb) = split_names(cb)?;
    if ra != rb {
        return None;
    }
    let mut what = vec![];
    for (k, v) in &nb {
        match na.get(k) {
            None => what.push(format!("{k} added")),
            Some(o) if o != v => what.push(format!("{k} changed")),
            _ => {}
        }
    }
    for k in na.keys().filter(|k| !nb.contains_key(*k)) {
        what.push(format!("{k} removed"));
    }
    Some(if what.is_empty() {
        "calculation settings only (expected)".into()
    } else {
        format!("defined names: {} (expected)", what.join(", "))
    })
}

/// Parts that hold cell notes: the comments part, its VML drawing, a sheet's rels.
fn is_note_part(lp: &str) -> bool {
    let name = lp.rsplit('/').next().unwrap_or(lp);
    (name.starts_with("comments") && name.ends_with(".xml"))
        || name.ends_with(".vml")
        || (lp.contains("worksheets/_rels/") && name.ends_with(".rels"))
}

/// Notes added or removed on purpose (`allow` holds "notes"): the comments and VML parts, and
/// in the sheet rels and `[Content_Types].xml` only the entries for those parts.
fn notes_note(part: &str, ca: &[u8], cb: &[u8], allow: &[String]) -> Option<String> {
    if !allow.iter().any(|x| x == "notes") {
        return None;
    }
    let lp = part.to_ascii_lowercase();
    let name = lp.rsplit('/').next().unwrap_or(&lp).to_string();
    if (name.starts_with("comments") && name.ends_with(".xml")) || name.ends_with(".vml") {
        return Some("cell notes changed (expected)".into());
    }
    if lp != "[content_types].xml" && !(lp.contains("worksheets/_rels/") && name.ends_with(".rels")) {
        return None;
    }
    use xle_core::xml::{unescape, TokKind, Tokenizer};
    // Drop the entries that belong to notes; what is left must be identical.
    fn strip(x: &[u8]) -> Vec<u8> {
        let mut cut = vec![];
        let mut tz = Tokenizer::new(x);
        while let Ok(Some(t)) = tz.next_tok() {
            if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
                continue;
            }
            let get = |k: &[u8]| t.attr(x, k).map(|v| unescape(v).to_ascii_lowercase()).unwrap_or_default();
            let note = match t.local(x) {
                b"Override" => {
                    let p = get(b"PartName");
                    let n = p.rsplit('/').next().unwrap_or("").to_string();
                    (n.starts_with("comments") && n.ends_with(".xml")) || n.ends_with(".vml")
                }
                b"Default" => get(b"Extension") == "vml",
                b"Relationship" => {
                    let ty = get(b"Type");
                    ty.ends_with("/comments") || ty.ends_with("/vmldrawing")
                }
                _ => false,
            };
            if note {
                cut.push((t.start, t.end));
            }
        }
        xle_core::rels::remove_spans(x, &cut)
    }
    let empty_rels =
        |x: &[u8]| lp.ends_with(".rels") && (x.is_empty() || memchr::memmem::find(x, b"<Relationship ").is_none());
    let (sa, sb) = (strip(ca), strip(cb));
    if sa == sb || (empty_rels(&sa) && empty_rels(&sb)) {
        return Some("entries for cell notes (expected)".into());
    }
    None
}

/// Tables added on purpose (`allow` holds "tables"): in a sheet's rels and `[Content_Types].xml`
/// only the entries for table parts changed.
fn table_entries_note(part: &str, ca: &[u8], cb: &[u8], allow: &[String]) -> Option<String> {
    if !allow.iter().any(|x| x == "tables") {
        return None;
    }
    let lp = part.to_ascii_lowercase();
    if lp != "[content_types].xml" && !(lp.contains("worksheets/_rels/") && lp.ends_with(".rels")) {
        return None;
    }
    use xle_core::xml::{unescape, TokKind, Tokenizer};
    fn strip(x: &[u8]) -> Vec<u8> {
        let mut cut = vec![];
        let mut tz = Tokenizer::new(x);
        while let Ok(Some(t)) = tz.next_tok() {
            if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
                continue;
            }
            let get = |k: &[u8]| t.attr(x, k).map(|v| unescape(v).to_ascii_lowercase()).unwrap_or_default();
            let table = match t.local(x) {
                b"Override" => get(b"ContentType").ends_with("spreadsheetml.table+xml"),
                b"Relationship" => get(b"Type").ends_with("/table"),
                _ => false,
            };
            if table {
                cut.push((t.start, t.end));
            }
        }
        xle_core::rels::remove_spans(x, &cut)
    }
    let empty_rels =
        |x: &[u8]| lp.ends_with(".rels") && (x.is_empty() || memchr::memmem::find(x, b"<Relationship ").is_none());
    let (sa, sb) = (strip(ca), strip(cb));
    (sa == sb || (empty_rels(&sa) && empty_rels(&sb))).then(|| "entries for the new table (expected)".to_string())
}

/// Hyperlinks added or removed on purpose (`allow` holds "hyperlinks"): in a sheet's rels only
/// hyperlink relationships changed.
fn link_entries_note(part: &str, ca: &[u8], cb: &[u8], allow: &[String]) -> Option<String> {
    let lp = part.to_ascii_lowercase();
    if !allow.iter().any(|x| x == "hyperlinks") || !(lp.contains("worksheets/_rels/") && lp.ends_with(".rels")) {
        return None;
    }
    let strip = strip_hyperlink_rels;
    let empty_rels =
        |x: &[u8]| lp.ends_with(".rels") && (x.is_empty() || memchr::memmem::find(x, b"<Relationship ").is_none());
    let (sa, sb) = (strip(ca), strip(cb));
    (sa == sb || (empty_rels(&sa) && empty_rels(&sb))).then(|| "hyperlink entries (expected)".to_string())
}

/// A rels part without its hyperlink relationships.
fn strip_hyperlink_rels(x: &[u8]) -> Vec<u8> {
    use xle_core::xml::{unescape, TokKind, Tokenizer};
    let mut cut = vec![];
    let mut tz = Tokenizer::new(x);
    while let Ok(Some(t)) = tz.next_tok() {
        if matches!(t.kind, TokKind::Start | TokKind::Empty)
            && t.local(x) == b"Relationship"
            && t.attr(x, b"Type").is_some_and(|v| unescape(v).ends_with("/hyperlink"))
        {
            cut.push((t.start, t.end));
        }
    }
    xle_core::rels::remove_spans(x, &cut)
}

/// An existing drawing that only received new anchors at its end (a chart added).
fn drawing_note(part: &str, ca: &[u8], cb: &[u8], allow: &[String]) -> Option<String> {
    let lp = part.to_ascii_lowercase();
    if !allow.iter().any(|x| x == "drawing") || !lp.contains("drawings/") || lp.ends_with(".rels") {
        return None;
    }
    let (_, _, close) = xle_core::layout::root_children(ca).ok()?;
    let (_, kids, close_b) = xle_core::layout::root_children(cb).ok()?;
    if cb.len() < ca.len() || cb[..close] != ca[..close] || cb[close_b..] != ca[close..] {
        return None;
    }
    let new: Vec<_> = kids.iter().filter(|k| k.start >= close).collect();
    if new.is_empty() {
        return None;
    }
    let pics = new.iter().filter(|k| memchr::memmem::find(&cb[k.start..k.end], b":pic>").is_some()).count();
    let charts = new.len() - pics;
    let mut what = vec![];
    if charts > 0 {
        what.push(format!("{charts} chart(s)"));
    }
    if pics > 0 {
        what.push(format!("{pics} picture(s)"));
    }
    Some(format!("{} appended to the drawing (expected)", what.join(" and ")))
}

/// Sheets renamed between `a` and `b` (same part, different name).
fn renamed_sheets(a: &[u8], b: &[u8]) -> R<Vec<(String, String)>> {
    let wa = Workbook::open(a.to_vec())?;
    let wb = Workbook::open(b.to_vec())?;
    let key = |n: &str| n.to_ascii_lowercase().replace('\\', "/");
    let mut out = vec![];
    for s in wb.sheets() {
        let Some(p) = &s.part else { continue };
        if let Some(o) = wa.sheets().iter().find(|x| x.part.as_deref().map(key) == Some(key(p))) {
            if o.name != s.name {
                out.push((o.name.clone(), s.name.clone()));
            }
        }
    }
    Ok(out)
}

pub fn diff(a: &[u8], b: &[u8], max_cells: usize) -> R<Value> {
    let mut v = diff_keep(a, b, max_cells)?;
    if let Some(o) = v.as_object_mut() {
        o.remove("_changed");
    }
    Ok(v)
}

/// Changed cells per sheet, from a diff made by [`diff_keep`] (at most 20,000).
pub fn changed_cells(v: &Value) -> Vec<(String, CellRef)> {
    let mut out = vec![];
    for (s, cells) in v["_changed"].as_object().into_iter().flatten() {
        for c in cells.as_array().into_iter().flatten() {
            if let Some(at) = c.as_str().and_then(|a| CellRef::parse(a).ok()) {
                out.push((s.clone(), at));
            }
        }
    }
    out
}

/// [`diff`] that keeps the internal `_changed` map (sheet -> changed cell addresses).
pub fn diff_keep(a: &[u8], b: &[u8], max_cells: usize) -> R<Value> {
    diff_allow(a, b, max_cells, &[])
}

/// [`diff_keep`] where changes to the sheet settings named in `allow`
/// (worksheet elements such as `cols`, `mergeCells`, `sheetViews`) are
/// expected: they are described, not flagged. Other setting changes are
/// described and flagged.
pub fn diff_allow(a: &[u8], b: &[u8], max_cells: usize, allow: &[String]) -> R<Value> {
    // A renamed sheet: compare against the original with the same rename
    // applied, so the reference updates it implies are expected and anything
    // else (a reference left pointing at the old name, other edits) shows.
    let renames = renamed_sheets(a, b)?;
    if !renames.is_empty() {
        let mut w = Workbook::open(a.to_vec())?;
        let mut ok = true;
        let mut refs = 0usize;
        let mut parts: Vec<String> = vec![];
        for (o, n) in &renames {
            match w.rename_sheet(o, n) {
                Ok(r) => {
                    refs += r.references_updated;
                    for p in r.parts_changed {
                        if !parts.contains(&p) {
                            parts.push(p);
                        }
                    }
                }
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            let a2 = w.save()?;
            let mut v = diff_inner(&a2, b, max_cells, allow)?;
            let l: Vec<String> =
                renames.iter().map(|(o, n)| format!("{} → {}", quote_sheet(o), quote_sheet(n))).collect();
            let verdict = v["verdict"].as_str().unwrap_or("").to_string();
            v["verdict"] = json!(format!(
                "Sheet renamed: {}; the rename rewrote {} (the sheet list and {refs} reference(s) to it, as Excel does). Apart from the rename: {verdict}",
                l.join(", "),
                parts.join(", ")
            ));
            v["rename_parts"] = json!(parts);
            if let Some(o) = v.as_object_mut() {
                o.remove("proof");
            }
            v["sheets_renamed"] = json!(renames.iter().map(|(o, n)| json!({"from": o, "to": n})).collect::<Vec<_>>());
            return Ok(v);
        }
    }
    // A deleted sheet: compare against the original with the same delete
    // replayed, and say what went with it.
    let deleted = deleted_sheets(a, b)?;
    if !deleted.is_empty() {
        let mut w = Workbook::open(a.to_vec())?;
        let mut reps = vec![];
        for n in &deleted {
            match w.delete_sheet(n, true) {
                Ok(r) => reps.push(r),
                Err(_) => return diff_inner(a, b, max_cells, allow),
            }
        }
        let a2 = w.save()?;
        let mut v = diff_inner(&a2, b, max_cells, allow)?;
        let mut parts = vec![];
        for r in &reps {
            let mut s = format!("{} ({} part(s) removed with it", quote_sheet(&r.sheet), r.parts_removed.len());
            if !r.ref_errors.is_empty() {
                let mut l: Vec<String> = r.ref_errors.iter().take(20).cloned().collect();
                if r.ref_errors.len() > 20 {
                    l.push(format!("…{} more", r.ref_errors.len() - 20));
                }
                s.push_str(&format!("; references to it are now #REF!: {}", l.join(", ")));
            }
            s.push(')');
            parts.push(s);
        }
        let verdict = v["verdict"].as_str().unwrap_or("").to_string();
        v["verdict"] = json!(format!("Sheet deleted: {}. Apart from the delete: {verdict}", parts.join(", ")));
        if let Some(o) = v.as_object_mut() {
            o.remove("proof");
        }
        v["sheets_deleted"] = json!(reps
            .iter()
            .map(|r| json!({"sheet": r.sheet, "parts_removed": r.parts_removed, "ref_errors": r.ref_errors}))
            .collect::<Vec<_>>());
        return Ok(v);
    }
    diff_inner(a, b, max_cells, allow)
}

/// Sheets of `a` that `b` no longer has (and whose part is gone too).
fn deleted_sheets(a: &[u8], b: &[u8]) -> R<Vec<String>> {
    let wa = Workbook::open(a.to_vec())?;
    let wb = Workbook::open(b.to_vec())?;
    let key = |n: &str| n.to_ascii_lowercase().replace('\\', "/");
    let parts_b: BTreeSet<String> = wb.part_names().iter().map(|p| key(p)).collect();
    Ok(wa
        .sheets()
        .iter()
        .filter(|s| !wb.sheets().iter().any(|x| x.name.eq_ignore_ascii_case(&s.name)))
        .filter(|s| s.part.as_deref().is_some_and(|p| !parts_b.contains(&key(p))))
        .map(|s| s.name.clone())
        .collect())
}

/// What an added part is, for the verdict.
fn added_kind(part: &str) -> &'static str {
    let l = part.to_ascii_lowercase();
    let name = l.rsplit('/').next().unwrap_or(&l);
    if l.contains("/charts/") {
        "chart"
    } else if name.starts_with("comments") || name.ends_with(".vml") || l.contains("threadedcomments") {
        "notes"
    } else if l.contains("/drawings/") {
        "drawing"
    } else if l.contains("/tables/") {
        "table"
    } else if l.contains("/media/") {
        "picture"
    } else if l.contains("/worksheets/") {
        "sheet"
    } else {
        "part"
    }
}

fn diff_inner(a: &[u8], b: &[u8], max_cells: usize, allow: &[String]) -> R<Value> {
    let (mut za, ea) = entries(a)?;
    let (mut zb, eb) = entries(b)?;
    let key = |n: &str| n.to_ascii_lowercase().replace('\\', "/");
    let bmap: HashMap<String, &Entry> = eb.iter().map(|e| (key(&e.name), e)).collect();
    let amap: HashMap<String, &Entry> = ea.iter().map(|e| (key(&e.name), e)).collect();
    let mut byte_identical = 0usize;
    let mut recompressed = vec![];
    let mut changed: Vec<(String, String)> = vec![];
    let mut removed = vec![];
    for e in &ea {
        match bmap.get(&key(&e.name)) {
            None => removed.push(e.name.clone()),
            Some(f) if f.crc == e.crc && f.raw == e.raw => byte_identical += 1,
            Some(f) => {
                if content(&mut za, &e.name)? == content(&mut zb, &f.name)? {
                    recompressed.push(e.name.clone());
                } else {
                    changed.push((e.name.clone(), f.name.clone()));
                }
            }
        }
    }
    let added: Vec<String> = eb.iter().filter(|e| !amap.contains_key(&key(&e.name))).map(|e| e.name.clone()).collect();

    // Map worksheet parts to sheet names.
    let mut wa = Workbook::open(a.to_vec())?;
    let mut wb = Workbook::open(b.to_vec())?;
    let meta_a = Meta::load(&mut wa)?;
    let meta_b = Meta::load(&mut wb)?;
    let sheets_by_part = |w: &Workbook| -> HashMap<String, String> {
        w.sheets()
            .iter()
            .filter(|s| s.kind == SheetKind::Worksheet)
            .filter_map(|s| Some((key(s.part.as_ref()?), s.name.clone())))
            .collect()
    };
    let spa = sheets_by_part(&wa);
    let spb = sheets_by_part(&wb);

    // Sheets that exist only in the after file, and the parts that came with them.
    let names_a = wa.sheet_names();
    let names_b = wb.sheet_names();
    let before_index: HashMap<String, usize> = names_a.iter().enumerate().map(|(i, n)| (n.to_lowercase(), i)).collect();
    let new_sheets: Vec<(String, Option<String>)> = wb
        .sheets()
        .iter()
        .filter(|s| !before_index.contains_key(&s.name.to_lowercase()))
        .map(|s| (s.name.clone(), s.part.clone()))
        .collect();
    let added_keys: BTreeSet<String> = added.iter().map(|n| key(n)).collect();
    let mut exp_added = BTreeSet::new();
    for (_, p) in &new_sheets {
        let Some(p) = p else { continue };
        exp_added.insert(key(p));
        let rp = xle_core::rels::rels_path_for(p);
        if added_keys.contains(&key(&rp)) {
            exp_added.insert(key(&rp));
            if let Ok(Some(rx)) = wb.read_part(&rp) {
                for r in xle_core::rels::parse_rels(&rx).unwrap_or_default() {
                    let t = key(&xle_core::rels::resolve_target(p, &r.target));
                    if !r.external && added_keys.contains(&t) {
                        exp_added.insert(t);
                    }
                }
            }
        }
    }
    // Charts added on purpose: parts that a relationship in the after file points
    // at (chart, drawing), and the rels files of parts that exist.
    // Any added part that a relationship points at (a chart, notes, a table, a picture) is an
    // addition, not damage: it is listed, and the entries that link it are expected.
    {
        let mut referenced: BTreeSet<String> = BTreeSet::new();
        for n in wb.part_names() {
            if !n.to_ascii_lowercase().ends_with(".rels") {
                continue;
            }
            let src = n.replace("_rels/", "").trim_end_matches(".rels").to_string();
            if let Ok(Some(rx)) = wb.read_part(&n) {
                for r in xle_core::rels::parse_rels(&rx).unwrap_or_default().into_iter().filter(|r| !r.external) {
                    referenced.insert(key(&xle_core::rels::resolve_target(&src, &r.target)));
                }
            }
        }
        let all_b: BTreeSet<String> = wb.part_names().iter().map(|n| key(n)).collect();
        for a in &added_keys {
            let rels_of_existing =
                a.ends_with(".rels") && all_b.contains(a.replace("_rels/", "").trim_end_matches(".rels"));
            if referenced.contains(a) || rels_of_existing {
                exp_added.insert(a.clone());
            }
        }
    }
    // Cell metadata added for spilling (dynamic-array) formulas, linked from the workbook.
    {
        let wbp = wb.workbook_part().to_string();
        if let Ok(Some(rx)) = wb.read_part(&xle_core::rels::rels_path_for(&wbp)) {
            for r in xle_core::rels::parse_rels(&rx).unwrap_or_default() {
                let t = key(&xle_core::rels::resolve_target(&wbp, &r.target));
                if !r.external && r.rel_type.ends_with("/sheetMetadata") && added_keys.contains(&t) {
                    exp_added.insert(t);
                }
            }
        }
    }
    let expect = Expect {
        added: exp_added.clone(),
        new_sheets: new_sheets.iter().map(|(n, _)| n.to_lowercase()).collect(),
        before_index,
    };

    let mut cells_out = vec![];
    let mut cells_total = 0usize;
    let mut sheets_out = vec![];
    let mut other = vec![];
    let mut warnings = vec![];
    let mut touched_sheets = BTreeSet::new();
    let mut changed_by_sheet: HashMap<String, Vec<CellRef>> = HashMap::new();
    for (pa, pb) in &changed {
        let (Some(sa), Some(sb)) = (spa.get(&key(pa)), spb.get(&key(pb))) else {
            let ca = content(&mut za, pa)?;
            let cb = content(&mut zb, pb)?;
            let mut ex = excerpt(&ca, &cb);
            if let Some(n) = note_for(pa, &ex)
                .map(str::to_string)
                .or_else(|| semantic_note(pa, &ca, &cb, &mut wb))
                .or_else(|| drawing_note(pa, &ca, &cb, allow))
                .or_else(|| workbook_note(pa, &ca, &cb, &expect, (&names_a, &names_b), allow))
                .or_else(|| names_note(pa, &ca, &cb, allow))
                .or_else(|| table_entries_note(pa, &ca, &cb, allow))
                .or_else(|| link_entries_note(pa, &ca, &cb, allow))
                .or_else(|| notes_note(pa, &ca, &cb, allow))
                .or_else(|| sheet_state_note(pa, &ca, &cb, allow))
                .or_else(|| structural_note(pa, &ca, &cb, &expect, &names_a, &names_b, allow))
            {
                ex["note"] = json!(n);
            } else {
                warnings.push(format!("{pa} changed"));
            }
            let mut o = Map::new();
            o.insert("part".into(), json!(pa));
            for (k, v) in ex.as_object().unwrap() {
                o.insert(k.clone(), v.clone());
            }
            other.push(Value::Object(o));
            continue;
        };
        let xa = wa.read_part(pa)?.unwrap_or_default();
        let xb = wb.read_part(pb)?.unwrap_or_default();
        let sa_spans = wa.cell_spans(sa)?;
        let sb_spans = wb.cell_spans(sb)?;
        let ma: BTreeMap<CellRef, (usize, usize)> = sa_spans.iter().map(|(c, s, e)| (*c, (*s, *e))).collect();
        let mb: BTreeMap<CellRef, (usize, usize)> = sb_spans.iter().map(|(c, s, e)| (*c, (*s, *e))).collect();
        let all: BTreeSet<CellRef> = ma.keys().chain(mb.keys()).copied().collect();
        let mut diff_cells = vec![];
        for c in all {
            let ba = ma.get(&c).map(|(s, e)| &xa[*s..*e]);
            let bb = mb.get(&c).map(|(s, e)| &xb[*s..*e]);
            if ba != bb {
                diff_cells.push(c);
            }
        }
        // Same value, formula and style, different bytes (e.g. a shared formula
        // written out as a plain one): re-encoded, not changed.
        let mut reencoded = BTreeSet::new();
        for c in &diff_cells {
            if let (Some(_), Some(_)) = (ma.get(c), mb.get(c)) {
                let a1 = c.to_a1();
                if let (Ok(x), Ok(y)) = (wa.get_cell(sa, &a1), wb.get_cell(sb, &a1)) {
                    if x == y {
                        reencoded.insert(*c);
                    }
                }
            }
        }
        let mut strip_a = remove_spans(&xa, diff_cells.iter().filter_map(|c| ma.get(c).copied()).collect());
        let mut strip_b = remove_spans(&xb, diff_cells.iter().filter_map(|c| mb.get(c).copied()).collect());
        // Sheet settings (merges, column widths, panes, rules, …) that changed
        // are described and compared separately from the cell data.
        // A chart's <drawing r:id> may need the relationships namespace declared on the root.
        // Declaring the namespace changes nothing by itself, whoever added it.
        {
            let decl = br#" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
            // Only the root element's open tag counts (a child may declare it locally).
            let root_tag_end = |x: &[u8]| {
                let mut tz = xle_core::xml::Tokenizer::new(x);
                while let Ok(Some(t)) = tz.next_tok() {
                    if t.kind == xle_core::xml::TokKind::Start {
                        return t.end;
                    }
                }
                0
            };
            let (ea, eb) = (root_tag_end(&strip_a), root_tag_end(&strip_b));
            if memchr::memmem::find(&strip_a[..ea], decl).is_none() {
                if let Some(i) = memchr::memmem::find(&strip_b[..eb], decl) {
                    strip_b = [&strip_b[..i], &strip_b[i + decl.len()..]].concat();
                }
            }
        }
        let settings = settings_changes(&strip_a, &strip_b);
        if !settings.is_empty() {
            let names: Vec<&[u8]> = settings.iter().map(|(n, _)| n.as_slice()).collect();
            strip_a = drop_children(&strip_a, &names);
            strip_b = drop_children(&strip_b, &names);
        }
        let mut rest_identical = strip_a == strip_b;
        let mut new_rows_note = false;
        let mut dim_note = None;
        if !rest_identical {
            // Writing outside the used range updates <dimension ref>.
            if let (Some(da), Some(db)) = (dimension_span(&strip_a), dimension_span(&strip_b)) {
                let (ra, rb) = (&strip_a[da.0..da.1], &strip_b[db.0..db.1]);
                if ra != rb {
                    dim_note = Some(format!(
                        "used range (<dimension>) {} → {}",
                        String::from_utf8_lossy(ra),
                        String::from_utf8_lossy(rb)
                    ));
                    strip_a = remove_spans(&strip_a, vec![da]);
                    strip_b = remove_spans(&strip_b, vec![db]);
                    rest_identical = strip_a == strip_b;
                }
            }
        }
        if !rest_identical {
            // Cells written into rows that did not exist need new <row> elements.
            let rows_a: BTreeSet<u32> = wa.row_numbers(sa, usize::MAX)?.into_iter().collect();
            let new_rows: BTreeSet<u32> =
                wb.row_numbers(sb, usize::MAX)?.into_iter().filter(|r| !rows_a.contains(r)).collect();
            if !new_rows.is_empty() {
                let spans = row_spans(&strip_b, &new_rows);
                if remove_spans(&strip_b, spans) == strip_a {
                    rest_identical = true;
                    new_rows_note = true;
                }
            }
        }
        let mut row_expand_note = false;
        if !rest_identical {
            // A self-closing <row/> that received a cell becomes <row>…</row>
            // (and an empty <sheetData/> becomes <sheetData>…</sheetData>).
            let (na, nb) = (
                collapse_empty_sheet_data(&collapse_empty_rows(&strip_a)),
                collapse_empty_sheet_data(&collapse_empty_rows(&strip_b)),
            );
            if na != strip_a || nb != strip_b {
                let nb2 = {
                    let rows_a: BTreeSet<u32> = wa.row_numbers(sa, usize::MAX)?.into_iter().collect();
                    let new_rows: BTreeSet<u32> =
                        wb.row_numbers(sb, usize::MAX)?.into_iter().filter(|r| !rows_a.contains(r)).collect();
                    if new_rows.is_empty() {
                        nb.clone()
                    } else {
                        let spans = row_spans(&nb, &new_rows);
                        remove_spans(&nb, spans)
                    }
                };
                let nb2 = collapse_empty_sheet_data(&nb2);
                if na == nb2 {
                    rest_identical = true;
                    row_expand_note = true;
                }
            }
        }
        let mut row_layout_note = false;
        if !rest_identical && allow.iter().any(|x| x == "rows") {
            // Rows hidden, shown or resized on purpose: compare without those row attributes
            // and without rows that hold no cells.
            if mask_row_layout(&strip_a) == mask_row_layout(&strip_b) {
                rest_identical = true;
                row_layout_note = true;
            }
        }
        let mut so = Map::new();
        so.insert("sheet".into(), json!(sb));
        so.insert("part".into(), json!(pb));
        so.insert("cells_changed".into(), json!(diff_cells.len() - reencoded.len()));
        if !reencoded.is_empty() {
            so.insert("cells_reencoded".into(), json!(reencoded.len()));
        }
        so.insert("rest_of_sheet_identical".into(), json!(rest_identical));
        let notes: Vec<String> = settings
            .iter()
            .map(|(_, d)| d.clone())
            .chain(dim_note)
            .chain((!reencoded.is_empty()).then(|| {
                format!(
                    "{} cell(s) re-encoded with the same value, formula and style (shared formulas written out)",
                    reencoded.len()
                )
            }))
            .chain(new_rows_note.then(|| "new <row> elements added to hold new cells".to_string()))
            .chain(row_expand_note.then(|| "empty <row/> elements expanded to hold new cells".to_string()))
            .chain(row_layout_note.then(|| "rows hidden, shown or resized".to_string()))
            .collect();
        if !notes.is_empty() {
            so.insert("note".into(), json!(notes.join("; ")));
        }
        let unexpected: Vec<&String> = settings
            .iter()
            .filter(|(n, _)| !allow.iter().any(|x| x.as_bytes() == n.as_slice()))
            .filter(|(n, _)| !additive_setting(n, &children_bytes(&xa, n), &children_bytes(&xb, n)))
            .map(|(_, d)| d)
            .collect();
        if !rest_identical {
            warnings.push(format!("sheet {sb}: XML outside the changed cells differs"));
            so.insert("rest_diff".into(), excerpt(&strip_a, &strip_b));
        } else if !unexpected.is_empty() {
            rest_identical = false;
            so.insert("rest_of_sheet_identical".into(), json!(false));
            warnings
                .push(format!("sheet {sb}: {}", unexpected.iter().map(|d| d.as_str()).collect::<Vec<_>>().join("; ")));
        }
        let _ = rest_identical;
        touched_sheets.insert(sb.clone());
        diff_cells.retain(|c| !reencoded.contains(c));
        changed_by_sheet.insert(sb.clone(), diff_cells.clone());
        sheets_out.push(Value::Object(so));
        for c in diff_cells {
            cells_total += 1;
            if cells_out.len() < max_cells {
                let a1 = c.to_a1();
                let ca = wa.get_cell(sa, &a1)?;
                let cb = wb.get_cell(sb, &a1)?;
                let mut o = Map::new();
                o.insert("cell".into(), json!(format!("{}!{}", quote_sheet(sb), a1)));
                o.insert("before".into(), cell_brief(&ca, &meta_a));
                o.insert("after".into(), cell_brief(&cb, &meta_b));
                if ca.style != cb.style {
                    o.insert("style".into(), json!([ca.style, cb.style]));
                }
                cells_out.push(Value::Object(o));
            }
        }
    }
    for r in &removed {
        let lr = r.to_ascii_lowercase();
        if allow.iter().any(|x| x == "notes") && is_note_part(&lr) {
            continue;
        }
        if !lr.ends_with("calcchain.xml") {
            warnings.push(format!("{r} removed"));
        }
    }
    for r in &added {
        if !exp_added.contains(&key(r)) {
            warnings.push(format!("{r} added"));
        }
    }
    let mut sheets_added = vec![];
    for (n, _) in &new_sheets {
        let cells = wb.cells(n).map(|c| c.len()).unwrap_or(0);
        sheets_added.push(json!({"sheet": n, "cells": cells}));
    }

    // Pivots whose source cells changed but that will not refresh on open.
    let mut stale = vec![];
    if !changed_by_sheet.is_empty() {
        for pc in wb.pivot_caches().unwrap_or_default() {
            let Ok(Some((si, range))) = wb.pivot_source_range(&pc.source) else { continue };
            let sname = wb.sheets()[si].name.clone();
            let n = changed_by_sheet.get(&sname).map(|v| v.iter().filter(|c| range.contains(**c)).count()).unwrap_or(0);
            if n > 0 && !pc.refresh_on_load {
                stale.push(json!({"pivot_cache": pc.part, "source": format!("{}!{}", quote_sheet(&sname), range.to_a1()), "cells_changed": n}));
            }
        }
    }

    let total_a = ea.len();
    let mut verdict = format!(
        "{cells_total} cell(s) changed{}. {byte_identical} of {total_a} parts byte-identical (same compressed bytes)",
        if touched_sheets.is_empty() {
            String::new()
        } else {
            format!(" in {}", touched_sheets.iter().map(|s| quote_sheet(s)).collect::<Vec<_>>().join(", "))
        }
    );
    if !recompressed.is_empty() {
        verdict.push_str(&format!(", {} recompressed with identical content", recompressed.len()));
    }
    verdict.push('.');
    let sheet_parts: BTreeSet<String> = new_sheets.iter().filter_map(|(_, p)| p.as_deref().map(key)).collect();
    let other_added: Vec<&String> = added
        .iter()
        .filter(|n| {
            exp_added.contains(&key(n)) && !n.to_ascii_lowercase().ends_with(".rels") && !sheet_parts.contains(&key(n))
        })
        .collect();
    if !other_added.is_empty() {
        // Grouped by what they are: "chart xl/charts/chart1.xml; notes xl/comments1.xml, …".
        let mut kinds: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for n in &other_added {
            kinds.entry(added_kind(n)).or_default().push(n.as_str());
        }
        verdict.push_str(&format!(
            " Parts added: {}.",
            kinds.iter().map(|(k, v)| format!("{k} {}", v.join(", "))).collect::<Vec<_>>().join("; ")
        ));
    }
    if !sheets_added.is_empty() {
        verdict.push_str(&format!(
            " New sheet(s): {}.",
            sheets_added
                .iter()
                .map(|s| format!("{} ({} cells)", quote_sheet(s["sheet"].as_str().unwrap_or("")), s["cells"]))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !sheets_out.is_empty()
        && sheets_out.iter().all(|s| s["rest_of_sheet_identical"] == json!(true) || s.get("note").is_some())
    {
        verdict.push_str(" In edited sheets, everything except the listed cells is byte-identical");
        let notes: Vec<String> = sheets_out
            .iter()
            .filter_map(|s| Some(format!("{}: {}", quote_sheet(s["sheet"].as_str()?), s["note"].as_str()?)))
            .collect();
        if notes.is_empty() {
            verdict.push('.');
        } else {
            verdict.push_str(&format!(" apart from {}.", notes.join("; ")));
        }
    }
    // Content changes outside the sheets that are additions, said in plain words.
    let mut plain = vec![];
    for o in &other {
        let n = o["note"].as_str().unwrap_or("");
        if n.starts_with("table ") && n.contains(" grew ") {
            plain.push(n.trim_end_matches(" (expected)").to_string());
        } else if o["part"].as_str().is_some_and(|p| p.to_ascii_lowercase().ends_with("workbook.xml")) {
            for x in n.trim_end_matches(" (expected)").split("; ") {
                if x.starts_with("added name") || x.starts_with("defined names:") {
                    plain.push(x.to_string());
                }
            }
        }
    }
    if !plain.is_empty() {
        let mut t = plain.join("; ");
        t[..1].make_ascii_uppercase();
        verdict.push_str(&format!(" {t}."));
    }
    let expected: Vec<String> = other
        .iter()
        .filter(|o| o.get("note").is_some())
        .filter(|o| !o["note"].as_str().is_some_and(|n| n.starts_with("table ") && n.contains(" grew ")))
        .map(|o| o["part"].as_str().unwrap_or("").to_string())
        .chain(
            removed
                .iter()
                .filter(|r| r.to_ascii_lowercase().ends_with("calcchain.xml"))
                .map(|r| format!("{r} dropped")),
        )
        .collect();
    if !expected.is_empty() {
        verdict.push_str(&format!(" Expected bookkeeping: {}.", expected.join(", ")));
    }
    if warnings.is_empty() {
        verdict.push_str(" Nothing else changed.");
    } else {
        verdict.push_str(&format!(" ATTENTION: {}.", warnings.join("; ")));
    }

    if !stale.is_empty() {
        verdict.push_str(&format!(
            " STALE: {} pivot cache(s) read changed cells and will show old numbers until refreshed in Excel.",
            stale.len()
        ));
    }
    // The one line an agent ends its reply with after an edit (only when nothing unexpected changed).
    let proof = if warnings.is_empty() {
        let mut extras: Vec<String> = vec![];
        for so in &sheets_out {
            let (Some(sh), Some(note)) = (so["sheet"].as_str(), so["note"].as_str()) else { continue };
            // The used range (<dimension>) is bookkeeping a reader does not care about.
            let rest: Vec<&str> = note.split("; ").filter(|x| !x.starts_with("used range")).collect();
            if !rest.is_empty() {
                extras.push(format!("{}: {}", quote_sheet(sh), rest.join("; ")));
            }
        }
        extras.extend(plain.iter().cloned());
        if !other_added.is_empty() {
            extras.push(format!(
                "parts added: {}",
                other_added.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
            ));
        }
        if !sheets_added.is_empty() {
            let names: Vec<String> =
                sheets_added.iter().map(|s| quote_sheet(s["sheet"].as_str().unwrap_or(""))).collect();
            extras.push(format!("new sheet(s): {}", names.join(", ")));
        }
        proof_line(&cells_out, cells_total, &extras)
    } else {
        None
    };
    let mut out = Map::new();
    out.insert("verdict".into(), json!(verdict));
    if let Some(p) = proof {
        out.insert("proof".into(), json!(p));
    }
    if !stale.is_empty() {
        out.insert("stale_pivots".into(), Value::Array(stale));
    }
    if !sheets_added.is_empty() {
        out.insert("sheets_added".into(), Value::Array(sheets_added));
    }
    out.insert("lossless".into(), json!(warnings.is_empty()));
    out.insert("cells_changed".into(), json!(cells_total));
    out.insert("cells".into(), Value::Array(cells_out));
    let mut changed_cells = Map::new();
    let mut budget = 20_000usize;
    for (sheet, cells) in &changed_by_sheet {
        let take: Vec<Value> = cells.iter().take(budget).map(|c| json!(c.to_a1())).collect();
        budget -= take.len();
        changed_cells.insert(sheet.clone(), Value::Array(take));
    }
    out.insert("_changed".into(), Value::Object(changed_cells));
    if cells_total > max_cells {
        out.insert("cells_omitted".into(), json!(cells_total - max_cells));
    }
    out.insert(
        "parts".into(),
        json!({
            "before": total_a,
            "after": eb.len(),
            "byte_identical": byte_identical,
            "recompressed_same_content": recompressed,
            "changed": changed.iter().map(|(a, _)| a.clone()).collect::<Vec<_>>(),
            "added": added,
            "removed": removed,
        }),
    );
    out.insert("sheets".into(), Value::Array(sheets_out));
    if !other.is_empty() {
        out.insert("other_changes".into(), Value::Array(other));
    }
    Ok(Value::Object(out))
}

/// "Only Data!B11 and Data!C11 changed (plus 8 formula result(s) that depend on them); everything else
/// is byte-identical." from the changed cells of a diff: a formula cell whose formula is the same and
/// only its cached result moved is a recalculated result; the others are the cells written. `extras`
/// are the other changes the verdict describes (a table that grew, column widths, a new sheet).
fn proof_line(cells: &[Value], total: usize, extras: &[String]) -> Option<String> {
    if total == 0 && extras.is_empty() {
        return None;
    }
    let formula = |v: &Value| v.get("f").and_then(Value::as_str).map(str::to_string);
    let recalc = |c: &Value| {
        c.get("style").is_none() && formula(&c["before"]).is_some() && formula(&c["before"]) == formula(&c["after"])
    };
    let listed_all = cells.len() >= total;
    let written: Vec<&str> = cells.iter().filter(|c| !recalc(c)).filter_map(|c| c["cell"].as_str()).collect();
    let n_recalc = cells.iter().filter(|c| recalc(c)).count();
    let what = if total == 0 {
        String::new()
    } else if !listed_all {
        format!("the {total} cells listed")
    } else if written.is_empty() {
        format!("{n_recalc} formula result(s)")
    } else if written.len() <= 6 {
        match written.split_last() {
            Some((last, [])) => last.to_string(),
            Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
            None => String::new(),
        }
    } else {
        // Many cells: one bounding range per sheet ("40 cells in Data!B2:C21").
        let mut boxes: Vec<(String, u32, u32, u32, u32)> = vec![];
        for r in &written {
            let Some((sh, a1)) = r.rsplit_once('!') else { continue };
            let Ok(c) = CellRef::parse(a1) else { continue };
            match boxes.iter_mut().find(|b| b.0 == sh) {
                Some(b) => {
                    b.1 = b.1.min(c.row);
                    b.2 = b.2.max(c.row);
                    b.3 = b.3.min(c.col);
                    b.4 = b.4.max(c.col);
                }
                None => boxes.push((sh.to_string(), c.row, c.row, c.col, c.col)),
            }
        }
        let ranges: Vec<String> = boxes
            .iter()
            .map(|b| {
                let (from, to) = (CellRef { row: b.1, col: b.3 }, CellRef { row: b.2, col: b.4 });
                format!("{}!{}:{}", b.0, from.to_a1(), to.to_a1())
            })
            .collect();
        format!("{} cells in {}", written.len(), ranges.join(", "))
    };
    let plus = if listed_all && !written.is_empty() && n_recalc > 0 {
        format!(" (plus {n_recalc} formula result(s) that depend on them)")
    } else {
        String::new()
    };
    Some(match (what.is_empty(), extras.is_empty()) {
        (false, true) => format!("Only {what} changed{plus}; everything else is byte-identical."),
        (false, false) => format!("Only {what} changed{plus}; also: {}. Nothing else changed.", extras.join("; ")),
        (true, _) => format!("Only this changed: {}. Nothing else changed.", extras.join("; ")),
    })
}

pub fn diff_text(v: &Value) -> String {
    let mut s = String::new();
    s.push_str(v["verdict"].as_str().unwrap_or(""));
    s.push('\n');
    for c in v["cells"].as_array().into_iter().flatten() {
        let style = c.get("style").map(|st| format!(" (style {} → {})", st[0], st[1])).unwrap_or_default();
        s.push_str(&format!(
            "  {}: {} → {}{}\n",
            c["cell"].as_str().unwrap_or(""),
            crate::util::brief_text(&c["before"]),
            crate::util::brief_text(&c["after"]),
            style
        ));
    }
    if let Some(n) = v["cells_omitted"].as_u64() {
        s.push_str(&format!("  …{n} more cells\n"));
    }
    for o in v["other_changes"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "  part {}: {}\n",
            o["part"].as_str().unwrap_or(""),
            o["note"].as_str().unwrap_or("changed")
        ));
        if o.get("note").is_none() {
            s.push_str(&format!(
                "    - {}\n    + {}\n",
                o["before"].as_str().unwrap_or(""),
                o["after"].as_str().unwrap_or("")
            ));
        }
    }
    for sh in v["sheets"].as_array().into_iter().flatten() {
        if sh["rest_of_sheet_identical"] == json!(false) {
            s.push_str(&format!(
                "  sheet {} non-cell XML: {}\n",
                sh["sheet"].as_str().unwrap_or(""),
                sh["note"].as_str().unwrap_or("differs")
            ));
            // An excerpt only when the XML outside the described settings differs.
            let d = &sh["rest_diff"];
            if let (Some(b), Some(a)) = (d["before"].as_str(), d["after"].as_str()) {
                if !b.trim().is_empty() || !a.trim().is_empty() {
                    s.push_str(&format!("    - {b}\n    + {a}\n"));
                }
            }
        }
    }
    s
}
