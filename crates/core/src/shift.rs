//! Inserting and deleting rows and columns, with every reference that points
//! at the moved cells updated the way Excel does it: cell formulas on every
//! sheet (shared formulas kept shared where still valid, expanded otherwise),
//! defined names (print areas, filter ranges), conditional formats and data
//! validations (ranges and formulas, x14 extensions and sparklines included),
//! merged cells, hyperlinks, autofilter, sort state, selection and panes, row
//! and column definitions and page breaks, tables, pivot cache sources, chart
//! series, drawing anchors and comments.
//!
//! What cannot be shifted safely is refused before anything changes: a table
//! header row or a table's columns being deleted, columns inserted inside a
//! table, an array formula split by the insertion, pivot tables below or right
//! of the change, comments in deleted cells.

use crate::cellref::{CellRef, MAX_COL, MAX_ROW};
use crate::error::{Error, Result};
use crate::formula::shift_formula;
use crate::refs::{parse_area, shift_refs, shift_sqref, Area, AreaKind, Shift};
use crate::rels::{parse_rels, rels_path_for, resolve_target};
use crate::structure::{apply_splices, offset_in, set_root_attr};
use crate::workbook::{SheetKind, Workbook};
use crate::xml::{escape, escape_text, escape_text_like, local_name, unescape, TokKind, Tokenizer};
use std::collections::HashMap;

fn refused(msg: String) -> Error {
    Error::Refused(msg)
}

/// Formula-holding text elements (worksheet `f`, CF `formula`, DV
/// `formula1/2`, x14 `xm:f`).
const FORMULA_ELEMS: &[&[u8]] = &[b"f", b"formula", b"formula1", b"formula2"];

fn area_to_cell(a: &Area) -> CellRef {
    CellRef { row: a.r1, col: a.c1 }
}

/// One `<f>` element inside a cell, as found by the scan.
#[derive(Clone)]
struct FInfo {
    /// `t` attribute.
    kind: String,
    si: Option<u32>,
    ref_attr: Option<String>,
    text: String,
}

/// Per-sheet context for rewriting.
struct Ctx<'a> {
    /// This sheet's name (unqualified refs belong to it).
    own: &'a str,
    /// The sheet whose rows/columns move.
    target: &'a str,
    s: Shift,
}

impl Ctx<'_> {
    fn is_target(&self) -> bool {
        self.own.eq_ignore_ascii_case(self.target)
    }
    fn map_cell(&self, at: CellRef) -> Option<CellRef> {
        if !self.is_target() {
            return Some(at);
        }
        if self.s.rows {
            let r = self.s.map(at.row)?;
            (r <= MAX_ROW).then_some(CellRef { row: r, col: at.col })
        } else {
            let c = self.s.map(at.col)?;
            (c <= MAX_COL).then_some(CellRef { row: at.row, col: c })
        }
    }
    fn formula(&self, f: &str) -> Option<String> {
        shift_refs(f, Some(self.own), self.target, self.s)
    }
}

/// Rebuild an `<f>` element with new attributes/text.
fn f_element(q: &str, attrs: &[(String, String)], text: &str, raw: &[u8]) -> Vec<u8> {
    let mut s = format!("<{q}");
    for (k, v) in attrs {
        s.push_str(&format!(" {k}=\"{v}\""));
    }
    if text.is_empty() {
        s.push_str("/>");
    } else {
        s.push_str(&format!(">{}</{q}>", escape_text_like(text, raw)));
    }
    s.into_bytes()
}

/// Shift one worksheet part. Returns None if nothing changed.
fn shift_sheet(xml: &[u8], cx: &Ctx) -> Result<Option<Vec<u8>>> {
    let tgt = cx.is_target();
    // ---- Pass 1: shared formula groups (master position/text, children).
    let mut masters: HashMap<u32, (CellRef, String)> = HashMap::new();
    let mut children: HashMap<u32, Vec<CellRef>> = HashMap::new();
    {
        let mut tz = Tokenizer::new(xml);
        let mut cell: Option<CellRef> = None;
        while let Some(t) = tz.next_tok()? {
            if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
                continue;
            }
            match t.local(xml) {
                b"c" => cell = t.attr(xml, b"r").and_then(crate::cellref::parse_a1),
                b"f" => {
                    if t.attr(xml, b"t") == Some(b"shared") {
                        if let (Some(si), Some(at)) =
                            (t.attr(xml, b"si").and_then(|v| std::str::from_utf8(v).ok()?.parse::<u32>().ok()), cell)
                        {
                            let text = if t.kind == TokKind::Start {
                                let s0 = t.end;
                                let e0 = tz.skip_to_end()?;
                                unescape(&xml[s0..e0]).into_owned()
                            } else {
                                String::new()
                            };
                            if text.is_empty() {
                                children.entry(si).or_default().push(at);
                            } else {
                                masters.insert(si, (at, text));
                            }
                        }
                    } else if t.kind == TokKind::Start {
                        tz.skip_to_end()?;
                    }
                }
                _ => {}
            }
        }
    }
    // Keep a group shared only if every child still derives to the right formula.
    let mut expand: HashMap<u32, bool> = HashMap::new();
    for (si, (m, text)) in &masters {
        let nm = cx.map_cell(*m);
        let new_text = cx.formula(text).unwrap_or_else(|| text.clone());
        let mut ok = nm.is_some();
        for c in children.get(si).into_iter().flatten() {
            if !ok {
                break;
            }
            let Some(nc) = cx.map_cell(*c) else { continue };
            let old_f = shift_formula(text, c.row as i64 - m.row as i64, c.col as i64 - m.col as i64);
            let want = cx.formula(&old_f).unwrap_or(old_f);
            let nm = nm.unwrap();
            let got = shift_formula(&new_text, nc.row as i64 - nm.row as i64, nc.col as i64 - nm.col as i64);
            ok = got == want;
        }
        expand.insert(*si, !ok);
    }

    // ---- Pass 2: splices.
    let mut sp: Vec<(usize, usize, Vec<u8>)> = vec![];
    let mut tz = Tokenizer::new(xml);
    let mut in_sd = false;
    let mut cell: Option<CellRef> = None;
    let mut in_row_breaks = false;
    let mut in_col_breaks = false;
    let mut removed_counts: HashMap<&'static str, usize> = HashMap::new();
    let mut count_attr_spans: Vec<(&'static str, usize, usize, u32)> = vec![];
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start | TokKind::Empty => {
                let local = t.local(xml).to_vec();
                let local = local.as_slice();
                if local == b"sheetData" {
                    in_sd = t.kind == TokKind::Start;
                    continue;
                }
                if in_sd {
                    match local {
                        b"row" if tgt && cx.s.rows => {
                            if let Some(v) = t.attr(xml, b"r") {
                                let r: u32 = std::str::from_utf8(v).ok().and_then(|x| x.parse().ok()).unwrap_or(0);
                                match cx.s.map(r) {
                                    Some(n) if n <= MAX_ROW => {
                                        if n != r {
                                            let o = offset_in(xml, v);
                                            sp.push((o, o + v.len(), n.to_string().into_bytes()));
                                        }
                                    }
                                    Some(_) => {
                                        return Err(refused(format!(
                                            "row {r} of {} would be pushed off the sheet",
                                            cx.own
                                        )));
                                    }
                                    None => {
                                        let end = if t.kind == TokKind::Start {
                                            tz.skip_to_end()?;
                                            tz.position()
                                        } else {
                                            t.end
                                        };
                                        sp.push((t.start, end, vec![]));
                                        continue;
                                    }
                                }
                            }
                        }
                        b"c" => {
                            cell = t.attr(xml, b"r").and_then(crate::cellref::parse_a1);
                            if let (Some(at), Some(v)) = (cell, t.attr(xml, b"r")) {
                                match cx.map_cell(at) {
                                    Some(n) => {
                                        if n != at {
                                            let o = offset_in(xml, v);
                                            sp.push((o, o + v.len(), n.to_a1().into_bytes()));
                                        }
                                    }
                                    None if !cx.s.rows && cx.s.count > 0 => {
                                        return Err(refused(format!(
                                            "{}!{} would be pushed off the sheet",
                                            cx.own,
                                            at.to_a1()
                                        )));
                                    }
                                    None => {
                                        if !cx.s.rows {
                                            let end = if t.kind == TokKind::Start {
                                                tz.skip_to_end()?;
                                                tz.position()
                                            } else {
                                                t.end
                                            };
                                            sp.push((t.start, end, vec![]));
                                            cell = None;
                                            continue;
                                        }
                                    }
                                }
                            }
                        }
                        b"f" => {
                            let q = String::from_utf8_lossy(t.qname(xml)).into_owned();
                            let (text, end, raw) = if t.kind == TokKind::Start {
                                let s0 = t.end;
                                let e0 = tz.skip_to_end()?;
                                (unescape(&xml[s0..e0]).into_owned(), tz.position(), &xml[s0..e0])
                            } else {
                                (String::new(), t.end, &xml[0..0])
                            };
                            let mut attrs: Vec<(String, String)> = t
                                .attrs(xml)
                                .map(|(k, v)| {
                                    (String::from_utf8_lossy(k).into_owned(), String::from_utf8_lossy(v).into_owned())
                                })
                                .collect();
                            let get = |k: &str| attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
                            let fi = FInfo {
                                kind: get("t").unwrap_or_default(),
                                si: get("si").and_then(|v| v.parse().ok()),
                                ref_attr: get("ref"),
                                text,
                            };
                            let Some(at) = cell else { continue };
                            let new_el: Option<Vec<u8>> = match fi.kind.as_str() {
                                "shared" => {
                                    let si = fi.si.unwrap_or(u32::MAX);
                                    let exp = expand.get(&si).copied().unwrap_or(false);
                                    if fi.text.is_empty() {
                                        // Child.
                                        if exp {
                                            masters.get(&si).map(|(m, mt)| {
                                                let old_f = shift_formula(
                                                    mt,
                                                    at.row as i64 - m.row as i64,
                                                    at.col as i64 - m.col as i64,
                                                );
                                                let nf = cx.formula(&old_f).unwrap_or(old_f);
                                                attrs.retain(|(k, _)| k != "t" && k != "si" && k != "ref");
                                                f_element(&q, &attrs, &nf, raw)
                                            })
                                        } else {
                                            None
                                        }
                                    } else if exp {
                                        let nf = cx.formula(&fi.text).unwrap_or(fi.text.clone());
                                        attrs.retain(|(k, _)| k != "t" && k != "si" && k != "ref");
                                        Some(f_element(&q, &attrs, &nf, raw))
                                    } else {
                                        let nf = cx.formula(&fi.text);
                                        let nref = fi
                                            .ref_attr
                                            .as_deref()
                                            .filter(|_| tgt)
                                            .and_then(|r| shift_sqref(r, cx.s))
                                            .filter(|n| Some(n.as_str()) != fi.ref_attr.as_deref());
                                        if nf.is_some() || nref.is_some() {
                                            for (k, v) in attrs.iter_mut() {
                                                if k == "ref" {
                                                    if let Some(n) = &nref {
                                                        *v = n.clone();
                                                    }
                                                }
                                            }
                                            Some(f_element(&q, &attrs, &nf.unwrap_or(fi.text.clone()), raw))
                                        } else {
                                            None
                                        }
                                    }
                                }
                                "array" | "dataTable" => {
                                    if tgt {
                                        if let Some(r) = fi.ref_attr.as_deref().and_then(parse_area) {
                                            let (lo, hi) = if cx.s.rows { (r.r1, r.r2) } else { (r.c1, r.c2) };
                                            let splits = if cx.s.count > 0 {
                                                cx.s.at > lo && cx.s.at <= hi
                                            } else {
                                                let last = cx.s.at + (-cx.s.count) as u32 - 1;
                                                !(last < lo || cx.s.at > hi) && !(cx.s.at <= lo && last >= hi)
                                            };
                                            if splits {
                                                return Err(refused(format!(
                                                    "the array formula at {}!{} ({}) would be split; edit it in Excel",
                                                    cx.own,
                                                    at.to_a1(),
                                                    r.to_text()
                                                )));
                                            }
                                        }
                                    }
                                    let nf = if fi.kind == "array" { cx.formula(&fi.text) } else { None };
                                    let nref = fi
                                        .ref_attr
                                        .as_deref()
                                        .filter(|_| tgt)
                                        .and_then(|r| shift_sqref(r, cx.s))
                                        .filter(|n| Some(n.as_str()) != fi.ref_attr.as_deref());
                                    if fi.kind == "dataTable"
                                        && tgt
                                        && cx.s.map(if cx.s.rows { at.row } else { at.col })
                                            != Some(if cx.s.rows { at.row } else { at.col })
                                    {
                                        return Err(refused(format!(
                                            "a what-if data table at {}!{} would move; edit it in Excel",
                                            cx.own,
                                            at.to_a1()
                                        )));
                                    }
                                    if nf.is_some() || nref.is_some() {
                                        for (k, v) in attrs.iter_mut() {
                                            if k == "ref" {
                                                if let Some(n) = &nref {
                                                    *v = n.clone();
                                                }
                                            }
                                        }
                                        Some(f_element(&q, &attrs, &nf.unwrap_or(fi.text.clone()), raw))
                                    } else {
                                        None
                                    }
                                }
                                _ => cx.formula(&fi.text).map(|nf| f_element(&q, &attrs, &nf, raw)),
                            };
                            if let Some(e) = new_el {
                                sp.push((t.start, end, e));
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                // ---- Outside sheetData.
                if local == b"rowBreaks" {
                    in_row_breaks = t.kind == TokKind::Start;
                }
                if local == b"colBreaks" {
                    in_col_breaks = t.kind == TokKind::Start;
                }
                // Formula text elements (CF, DV, x14 `xm:f`).
                if t.kind == TokKind::Start && FORMULA_ELEMS.contains(&local) {
                    let s0 = t.end;
                    let e0 = tz.skip_to_end()?;
                    let raw = &xml[s0..e0];
                    if !raw.contains(&b'<') {
                        let text = unescape(raw);
                        if let Some(nf) = cx.formula(&text) {
                            sp.push((s0, e0, escape_text_like(&nf, raw).into_bytes()));
                        }
                    }
                    continue;
                }
                if !tgt {
                    continue;
                }
                // x14 `xm:sqref` text.
                if t.kind == TokKind::Start && local == b"sqref" {
                    let s0 = t.end;
                    let e0 = tz.skip_to_end()?;
                    let text = unescape(&xml[s0..e0]).into_owned();
                    match shift_sqref(&text, cx.s) {
                        Some(n) if n != text => sp.push((s0, e0, escape_text(&n).into_owned().into_bytes())),
                        Some(_) => {}
                        None => {
                            return Err(refused(format!(
                                "an Excel 2010 conditional format or sparkline on {} covers only deleted cells ({text}); remove it in Excel first",
                                cx.own
                            )))
                        }
                    }
                    continue;
                }
                match local {
                    b"col" if !cx.s.rows => {
                        let (Some(mn), Some(mx)) = (t.attr(xml, b"min"), t.attr(xml, b"max")) else { continue };
                        let p = |v: &[u8]| std::str::from_utf8(v).ok().and_then(|x| x.parse::<u32>().ok());
                        let (Some(a), Some(b)) = (p(mn), p(mx)) else { continue };
                        match cx.s.map_span(a, b) {
                            Some((na, nb)) => {
                                let nb = nb.min(MAX_COL);
                                if na != a {
                                    let o = offset_in(xml, mn);
                                    sp.push((o, o + mn.len(), na.to_string().into_bytes()));
                                }
                                if nb != b {
                                    let o = offset_in(xml, mx);
                                    sp.push((o, o + mx.len(), nb.to_string().into_bytes()));
                                }
                            }
                            None => {
                                let end = if t.kind == TokKind::Start {
                                    tz.skip_to_end()?;
                                    tz.position()
                                } else {
                                    t.end
                                };
                                sp.push((t.start, end, vec![]));
                            }
                        }
                        continue;
                    }
                    b"brk" if (in_row_breaks && cx.s.rows) || (in_col_breaks && !cx.s.rows) => {
                        if let Some(v) = t.attr(xml, b"id") {
                            if let Some(id) = std::str::from_utf8(v).ok().and_then(|x| x.parse::<u32>().ok()) {
                                // A break id is the row/column after which the page breaks.
                                match cx.s.map(id) {
                                    Some(n) if n != id => {
                                        let o = offset_in(xml, v);
                                        sp.push((o, o + v.len(), n.to_string().into_bytes()));
                                    }
                                    Some(_) => {}
                                    None => {
                                        sp.push((t.start, t.end, vec![]));
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    b"mergeCells" | b"dataValidations" | b"conditionalFormatting"
                        if local != b"conditionalFormatting" =>
                    {
                        if let Some(v) = t.attr(xml, b"count") {
                            let n = std::str::from_utf8(v).ok().and_then(|x| x.parse().ok()).unwrap_or(0);
                            let name = if local == b"mergeCells" { "mergeCell" } else { "dataValidation" };
                            let o = offset_in(xml, v);
                            count_attr_spans.push((name, o, o + v.len(), n));
                        }
                    }
                    _ => {}
                }
                // Range attributes.
                let removable = matches!(
                    local,
                    b"mergeCell"
                        | b"hyperlink"
                        | b"conditionalFormatting"
                        | b"dataValidation"
                        | b"protectedRange"
                        | b"ignoredError"
                        | b"cellWatch"
                );
                let mut el_removed = false;
                let mut attr_sp = vec![];
                for (k, v) in t.attrs(xml) {
                    let k = local_name(k);
                    let is_range = matches!(k, b"ref" | b"sqref" | b"activeCell" | b"topLeftCell")
                        || (k == b"r" && local == b"cellWatch");
                    if !is_range {
                        continue;
                    }
                    let text = unescape(v).into_owned();
                    match shift_sqref(&text, cx.s) {
                        Some(n) if n != text => {
                            let o = offset_in(xml, v);
                            attr_sp.push((o, o + v.len(), escape(&n).into_owned().into_bytes()));
                        }
                        Some(_) => {}
                        None => {
                            if removable {
                                el_removed = true;
                            } else if matches!(local, b"selection" | b"pane" | b"sheetView" | b"dimension") {
                                let o = offset_in(xml, v);
                                let first = CellRef {
                                    row: if cx.s.rows { cx.s.at.max(2) - 1 } else { 1 },
                                    col: if cx.s.rows { 1 } else { cx.s.at.max(2) - 1 },
                                };
                                attr_sp.push((o, o + v.len(), first.to_a1().into_bytes()));
                            } else {
                                return Err(refused(format!(
                                    "the {} range {text} on {} would be deleted entirely; change it in Excel first",
                                    String::from_utf8_lossy(local),
                                    cx.own
                                )));
                            }
                        }
                    }
                }
                if el_removed {
                    let end = if t.kind == TokKind::Start {
                        tz.skip_to_end()?;
                        tz.position()
                    } else {
                        t.end
                    };
                    sp.push((t.start, end, vec![]));
                    let name: &'static str = match local {
                        b"mergeCell" => "mergeCell",
                        b"dataValidation" => "dataValidation",
                        _ => "other",
                    };
                    *removed_counts.entry(name).or_default() += 1;
                } else {
                    sp.extend(attr_sp);
                }
            }
            TokKind::End => match t.local(xml) {
                b"sheetData" => in_sd = false,
                b"c" => cell = None,
                b"rowBreaks" => in_row_breaks = false,
                b"colBreaks" => in_col_breaks = false,
                _ => {}
            },
            _ => {}
        }
    }
    for (name, s0, e0, n) in count_attr_spans {
        if let Some(r) = removed_counts.get(name) {
            sp.push((s0, e0, n.saturating_sub(*r as u32).to_string().into_bytes()));
        }
    }
    if sp.is_empty() {
        return Ok(None);
    }
    Ok(Some(apply_splices(xml, sp)))
}

/// Shift 0-based row/column numbers inside drawing anchors and VML.
fn shift_zero_based(cx: &Ctx, v: u32) -> u32 {
    match cx.s.map(v + 1) {
        Some(n) => n.min(if cx.s.rows { MAX_ROW } else { MAX_COL }) - 1,
        None => cx.s.at - 1, // inside a deleted span: clamp to where the span was
    }
}

fn shift_drawing(xml: &[u8], cx: &Ctx) -> Result<Option<Vec<u8>>> {
    let want: &[u8] = if cx.s.rows { b"row" } else { b"col" };
    let mut sp = vec![];
    let mut tz = Tokenizer::new(xml);
    let mut in_anchor = 0;
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start => {
                let l = t.local(xml);
                if l == b"from" || l == b"to" {
                    in_anchor += 1;
                } else if in_anchor > 0 && l == want {
                    let s0 = t.end;
                    let e0 = tz.skip_to_end()?;
                    if let Some(v) = std::str::from_utf8(&xml[s0..e0]).ok().and_then(|x| x.trim().parse::<u32>().ok()) {
                        let n = shift_zero_based(cx, v);
                        if n != v {
                            sp.push((s0, e0, n.to_string().into_bytes()));
                        }
                    }
                }
            }
            TokKind::End => {
                let l = t.local(xml);
                if (l == b"from" || l == b"to") && in_anchor > 0 {
                    in_anchor -= 1;
                }
            }
            _ => {}
        }
    }
    Ok((!sp.is_empty()).then(|| apply_splices(xml, sp)))
}

fn shift_vml(xml: &[u8], cx: &Ctx) -> Result<Option<Vec<u8>>> {
    let mut sp = vec![];
    let mut tz = Tokenizer::new(xml);
    while let Some(t) = tz.next_tok()? {
        if t.kind != TokKind::Start {
            continue;
        }
        let l = t.local(xml).to_vec();
        let one = (cx.s.rows && l == b"Row") || (!cx.s.rows && l == b"Column");
        if one || l == b"Anchor" {
            let s0 = t.end;
            let e0 = tz.skip_to_end()?;
            let text = String::from_utf8_lossy(&xml[s0..e0]).into_owned();
            if one {
                if let Ok(v) = text.trim().parse::<u32>() {
                    let n = shift_zero_based(cx, v);
                    if n != v {
                        let lead = text.len() - text.trim_start().len();
                        let trail = text.trim_end().len();
                        sp.push((s0, e0, format!("{}{n}{}", &text[..lead], &text[trail..]).into_bytes()));
                    }
                }
            } else {
                // LeftCol, LeftOff, TopRow, TopOff, RightCol, RightOff, BottomRow, BottomOff
                let mut parts: Vec<String> = text.split(',').map(|x| x.to_string()).collect();
                if parts.len() == 8 {
                    let idx: [usize; 2] = if cx.s.rows { [2, 6] } else { [0, 4] };
                    let mut changed = false;
                    for i in idx {
                        if let Ok(v) = parts[i].trim().parse::<u32>() {
                            let n = shift_zero_based(cx, v);
                            if n != v {
                                let lead = parts[i].len() - parts[i].trim_start().len();
                                let trail = parts[i].trim_end().len();
                                parts[i] = format!("{}{n}{}", &parts[i][..lead], &parts[i][trail..]);
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        sp.push((s0, e0, parts.join(",").into_bytes()));
                    }
                }
            }
        }
    }
    Ok((!sp.is_empty()).then(|| apply_splices(xml, sp)))
}

/// Shift the `ref` attributes of `<comment>` / `<threadedComment>` elements.
fn shift_comments(xml: &[u8], cx: &Ctx) -> Result<Option<Vec<u8>>> {
    let mut sp = vec![];
    let mut tz = Tokenizer::new(xml);
    while let Some(t) = tz.next_tok()? {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && matches!(t.local(xml), b"comment" | b"threadedComment")
        {
            if let Some(v) = t.attr(xml, b"ref") {
                if let Some(at) = crate::cellref::parse_a1(v) {
                    match cx.map_cell(at) {
                        Some(n) if n != at => {
                            let o = offset_in(xml, v);
                            sp.push((o, o + v.len(), n.to_a1().into_bytes()));
                        }
                        Some(_) => {}
                        None => {
                            return Err(refused(format!(
                                "{}!{} has a comment in the cells to delete; delete the comment first",
                                cx.own,
                                at.to_a1()
                            )))
                        }
                    }
                }
            }
        }
    }
    Ok((!sp.is_empty()).then(|| apply_splices(xml, sp)))
}

/// Shift the `ref` of a table (and of its autoFilter) and A1 refs in its column formulas.
fn shift_table(xml: &[u8], cx: &Ctx) -> Result<Option<Vec<u8>>> {
    use crate::cellref::Range;
    let mut sp = vec![];
    let mut tz = Tokenizer::new(xml);
    // With a totals row, the table's filter covers the header and data rows: rows
    // inserted just above the totals row are data rows, so the filter follows the
    // table's new data range (shifting it alone would stop one block short).
    let mut data_rows: Option<(String, String)> = None;
    while let Some(t) = tz.next_tok()? {
        if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
            continue;
        }
        let l = t.local(xml);
        if cx.is_target() && l == b"table" {
            let totals: u32 =
                t.attr(xml, b"totalsRowCount").and_then(|v| std::str::from_utf8(v).ok()?.parse().ok()).unwrap_or(0);
            if let Some(old) = t.attr(xml, b"ref").map(|v| unescape(v).into_owned()) {
                let new = shift_sqref(&old, cx.s).unwrap_or_else(|| old.clone());
                let strip = |r: &str| -> Option<String> {
                    let mut g = Range::parse(r)?;
                    (g.last.row >= g.first.row + totals).then(|| {
                        g.last.row -= totals;
                        g.to_a1()
                    })
                };
                if totals > 0 {
                    if let (Some(o), Some(n)) = (strip(&old), strip(&new)) {
                        data_rows = Some((o, n));
                    }
                }
            }
        }
        if cx.is_target() && l == b"autoFilter" {
            if let (Some(v), Some((o, n))) = (t.attr(xml, b"ref"), &data_rows) {
                if unescape(v).eq_ignore_ascii_case(o) {
                    if n != o {
                        let off = offset_in(xml, v);
                        sp.push((off, off + v.len(), n.clone().into_bytes()));
                    }
                    continue;
                }
            }
        }
        if cx.is_target() && matches!(l, b"table" | b"autoFilter" | b"sortState" | b"sortCondition") {
            if let Some(v) = t.attr(xml, b"ref") {
                let text = unescape(v).into_owned();
                if let Some(n) = shift_sqref(&text, cx.s).filter(|n| *n != text) {
                    let o = offset_in(xml, v);
                    sp.push((o, o + v.len(), n.into_bytes()));
                }
            }
        }
        if t.kind == TokKind::Start && matches!(l, b"calculatedColumnFormula" | b"totalsRowFormula") {
            let s0 = t.end;
            let e0 = tz.skip_to_end()?;
            let text = unescape(&xml[s0..e0]);
            if let Some(nf) = cx.formula(&text) {
                sp.push((s0, e0, escape_text_like(&nf, &xml[s0..e0]).into_bytes()));
            }
        }
    }
    Ok((!sp.is_empty()).then(|| apply_splices(xml, sp)))
}

/// Chart series formulas (`c:f`) and other formula texts in a chart part.
fn shift_chart(xml: &[u8], target: &str, s: Shift) -> Result<Option<Vec<u8>>> {
    let mut sp = vec![];
    let mut tz = Tokenizer::new(xml);
    while let Some(t) = tz.next_tok()? {
        if t.kind == TokKind::Start && t.local(xml) == b"f" {
            let s0 = t.end;
            let e0 = tz.skip_to_end()?;
            let text = unescape(&xml[s0..e0]);
            if let Some(nf) = shift_refs(&text, None, target, s) {
                sp.push((s0, e0, escape_text_like(&nf, &xml[s0..e0]).into_bytes()));
            }
        }
    }
    Ok((!sp.is_empty()).then(|| apply_splices(xml, sp)))
}

/// A summary of what an insert/delete changed, for reports.
#[derive(Debug, Default, Clone)]
pub struct ShiftReport {
    pub parts_changed: Vec<String>,
    pub notes: Vec<String>,
}

impl Workbook {
    /// Insert `count` empty rows before row `at` (1-based) on `sheet`.
    pub fn insert_rows(&mut self, sheet: &str, at: u32, count: u32) -> Result<ShiftReport> {
        self.shift_cells(sheet, Shift { rows: true, at, count: count as i64 })
    }
    /// Delete `count` rows starting at row `at`.
    pub fn delete_rows(&mut self, sheet: &str, at: u32, count: u32) -> Result<ShiftReport> {
        self.shift_cells(sheet, Shift { rows: true, at, count: -(count as i64) })
    }
    /// Insert `count` empty columns before column `at` (1 = A).
    pub fn insert_cols(&mut self, sheet: &str, at: u32, count: u32) -> Result<ShiftReport> {
        self.shift_cells(sheet, Shift { rows: false, at, count: count as i64 })
    }
    /// Delete `count` columns starting at column `at`.
    pub fn delete_cols(&mut self, sheet: &str, at: u32, count: u32) -> Result<ShiftReport> {
        self.shift_cells(sheet, Shift { rows: false, at, count: -(count as i64) })
    }

    fn shift_cells(&mut self, sheet: &str, s: Shift) -> Result<ShiftReport> {
        let what = if s.rows { "row" } else { "column" };
        let max = if s.rows { MAX_ROW } else { MAX_COL };
        if s.count == 0 || s.at == 0 || s.at > max || (s.count < 0 && s.at as i64 - s.count - 1 > max as i64) {
            return Err(Error::InvalidRef(format!("{what} {} (count {})", s.at, s.count)));
        }
        self.flush()?;
        let si = self.sheet_idx(sheet)?;
        let info = self.sheets[si].clone();
        if info.kind != SheetKind::Worksheet {
            return Err(Error::NotAWorksheet(sheet.to_string()));
        }
        let target = info.name.clone();
        let part = info.part.clone().ok_or_else(|| Error::Package(format!("sheet {sheet} has no part")))?;
        let span = |lo: u32, hi: u32| -> (bool, bool) {
            // (touches, covers): does the change touch [lo, hi], and for a delete, remove it all?
            if s.count > 0 {
                (s.at > lo && s.at <= hi, false)
            } else {
                let last = s.at + (-s.count) as u32 - 1;
                (!(last < lo || s.at > hi), s.at <= lo && last >= hi)
            }
        };
        // ---- Preflight: tables on the sheet.
        for t in self.tables()?.into_iter().filter(|t| t.sheet == si) {
            let r = t.range;
            if s.rows {
                if s.count < 0 {
                    let (touch, covers) = span(r.first.row, r.last.row);
                    if touch && !covers {
                        if let Some(h) = t.header_row() {
                            if span(h, h).0 {
                                return Err(refused(format!(
                                    "the rows to delete include the header row of table {}",
                                    t.display_name
                                )));
                            }
                        }
                        let body = (r.first.row + t.header_rows, r.last.row.saturating_sub(t.totals_rows));
                        if body.0 <= body.1 && span(body.0, body.1).1 {
                            return Err(refused(format!(
                                "the rows to delete are all the data rows of table {}",
                                t.display_name
                            )));
                        }
                        if t.totals_rows > 0 && span(r.last.row, r.last.row).0 {
                            return Err(refused(format!(
                                "the rows to delete include the totals row of table {}",
                                t.display_name
                            )));
                        }
                    }
                    if covers {
                        return Err(refused(format!(
                            "the rows to delete contain all of table {}; delete the table in Excel",
                            t.display_name
                        )));
                    }
                }
            } else {
                let (touch, covers) = span(r.first.col, r.last.col);
                if s.count > 0 && touch {
                    return Err(refused(format!(
                        "inserting columns inside table {} would need new table columns; add the column at the table's right edge in Excel, or insert outside the table",
                        t.display_name
                    )));
                }
                if s.count < 0 && (touch || covers) {
                    return Err(refused(format!("the columns to delete overlap table {}", t.display_name)));
                }
            }
        }
        // ---- Preflight: pivot tables located on the sheet at or after the change.
        let sheet_rels = self.pkg.read(&rels_path_for(&part))?;
        let rels = match &sheet_rels {
            Some(x) => parse_rels(x)?,
            None => vec![],
        };
        for r in rels.iter().filter(|r| r.rel_type.ends_with("/pivotTable") && !r.external) {
            let p = resolve_target(&part, &r.target);
            let x = self.pkg.read(&p)?.unwrap_or_default();
            let mut tz = Tokenizer::new(&x);
            while let Some(t) = tz.next_tok()? {
                if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&x) == b"location" {
                    if let Some(a) = t.attr(&x, b"ref").and_then(|v| parse_area(&unescape(v))) {
                        let (lo, hi) = if s.rows { (a.r1, a.r2) } else { (a.c1, a.c2) };
                        let first_moved = s.at;
                        if hi >= first_moved || span(lo, hi).0 {
                            return Err(refused(format!(
                                "a pivot table at {}!{} is at or after the {what}s that would move; move it or change the layout in Excel",
                                target,
                                a.to_text()
                            )));
                        }
                    }
                    break;
                }
            }
        }
        let mut rep = ShiftReport::default();
        let cx_t = Ctx { own: &target, target: &target, s };
        // ---- Sheet-local parts: comments, VML, drawings, threaded comments (checked before writing anything).
        let mut writes: Vec<(String, Vec<u8>)> = vec![];
        for r in rels.iter().filter(|r| !r.external) {
            let p = resolve_target(&part, &r.target);
            let ty = r.rel_type.rsplit('/').next().unwrap_or("");
            let Some(x) = self.pkg.read(&p)? else { continue };
            let new = match ty {
                "comments" | "threadedComment" => shift_comments(&x, &cx_t)?,
                "vmlDrawing" => shift_vml(&x, &cx_t)?,
                "drawing" => shift_drawing(&x, &cx_t)?,
                "table" => shift_table(&x, &cx_t)?,
                _ => None,
            };
            if let Some(n) = new {
                writes.push((p, n));
            }
        }
        // ---- Every worksheet (the target, and formulas elsewhere pointing at it).
        for (i, sh) in self.sheets.clone().iter().enumerate() {
            if sh.kind != SheetKind::Worksheet {
                continue;
            }
            let Some(p) = &sh.part else { continue };
            let Some(x) = self.pkg.read(p)? else { continue };
            let cx = Ctx { own: &sh.name, target: &target, s };
            if i != si {
                // Cheap skip: no mention of the target sheet name.
                let low = x.to_ascii_lowercase();
                let needle = target.to_ascii_lowercase().replace('\'', "''");
                if memchr::memmem::find(&low, needle.as_bytes()).is_none() {
                    continue;
                }
                // Tables on other sheets may have column formulas pointing at the target.
                let orels = self.pkg.read(&rels_path_for(p))?;
                for r in orels.as_deref().map(parse_rels).transpose()?.unwrap_or_default() {
                    if r.rel_type.ends_with("/table") && !r.external {
                        let tp = resolve_target(p, &r.target);
                        if let Some(tx) = self.pkg.read(&tp)? {
                            if let Some(n) = shift_table(&tx, &cx)? {
                                writes.push((tp, n));
                            }
                        }
                    }
                }
            }
            if let Some(n) = shift_sheet(&x, &cx)? {
                writes.push((p.clone(), n));
            }
        }
        // ---- Defined names.
        let wb_part = self.wb_part.clone();
        let wbx = self.pkg.read(&wb_part)?.unwrap_or_default();
        {
            let names = self.sheet_names();
            let mut sp = vec![];
            let mut tz = Tokenizer::new(&wbx);
            while let Some(t) = tz.next_tok()? {
                if t.kind == TokKind::Start && t.local(&wbx) == b"definedName" {
                    let own = t
                        .attr(&wbx, b"localSheetId")
                        .and_then(|v| std::str::from_utf8(v).ok()?.parse::<usize>().ok())
                        .and_then(|i| names.get(i).cloned());
                    let s0 = t.end;
                    let e0 = tz.skip_to_end()?;
                    let text = unescape(&wbx[s0..e0]);
                    if let Some(nf) = shift_refs(&text, own.as_deref(), &target, s) {
                        if nf.contains("#REF!") && !text.contains("#REF!") {
                            let name = t.attr(&wbx, b"name").map(|v| unescape(v).into_owned()).unwrap_or_default();
                            rep.notes
                                .push(format!("defined name {name} pointed only at deleted cells: it is now #REF!"));
                        }
                        sp.push((s0, e0, escape_text_like(&nf, &wbx[s0..e0]).into_bytes()));
                    }
                }
            }
            if !sp.is_empty() {
                writes.push((wb_part.clone(), apply_splices(&wbx, sp)));
            }
        }
        // ---- Charts anywhere in the package.
        for p in self.pkg.part_names() {
            let l = p.to_ascii_lowercase();
            if l.starts_with("xl/charts/chart") && l.ends_with(".xml") {
                if let Some(x) = self.pkg.read(&p)? {
                    if let Some(n) = shift_chart(&x, &target, s)? {
                        writes.push((p.clone(), n));
                    }
                }
            }
        }
        // ---- Pivot cache sources on the target sheet.
        for pc in self.pivot_caches()? {
            if let crate::structure::PivotSource::Range { sheet: ps, range } = &pc.source {
                if !ps.eq_ignore_ascii_case(&target) {
                    continue;
                }
                let a = Area {
                    kind: AreaKind::Range,
                    r1: range.first.row,
                    c1: range.first.col,
                    r2: range.last.row,
                    c2: range.last.col,
                    abs_r1: false,
                    abs_c1: false,
                    abs_r2: false,
                    abs_c2: false,
                };
                let Some(n) = s.map_area(&a) else {
                    return Err(refused(format!("the source of pivot cache {} would be deleted entirely", pc.part)));
                };
                if n != a {
                    let x = self.pkg.read(&pc.part)?.unwrap_or_default();
                    let new_ref =
                        crate::cellref::Range { first: area_to_cell(&n), last: CellRef { row: n.r2, col: n.c2 } }
                            .to_a1();
                    let mut sp = vec![];
                    let mut tz = Tokenizer::new(&x);
                    while let Some(t) = tz.next_tok()? {
                        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&x) == b"worksheetSource" {
                            if let Some(v) = t.attr(&x, b"ref") {
                                let o = offset_in(&x, v);
                                sp.push((o, o + v.len(), new_ref.clone().into_bytes()));
                            }
                            break;
                        }
                    }
                    let mut nx = apply_splices(&x, sp);
                    if let Some(f) = set_root_attr(&nx, b"pivotCacheDefinition", "refreshOnLoad", "1")? {
                        nx = f;
                    }
                    rep.notes.push(format!(
                        "pivot cache {} source is now {}!{}; set to refresh when opened",
                        pc.part, target, new_ref
                    ));
                    writes.push((pc.part.clone(), nx));
                }
            }
        }
        // ---- Commit (nothing above has written).
        for (p, x) in writes {
            rep.parts_changed.push(p.clone());
            self.pkg.write(&p, x);
        }
        self.loaded.clear();
        self.tables = None;
        self.dirty.clear();
        self.any_edit = true;
        self.formulas_touched = true;
        let n = s.count.unsigned_abs();
        let label = |v: u32| if s.rows { v.to_string() } else { crate::cellref::col_to_letters(v) };
        let desc = if s.count > 0 {
            format!("inserted {n} {what}(s) at {target}!{}", label(s.at))
        } else {
            format!("deleted {what}(s) {target}!{}:{}", label(s.at), label(s.at + n as u32 - 1))
        };
        rep.notes.insert(0, format!("{desc}; references in {} part(s) updated", rep.parts_changed.len()));
        self.notes.extend(rep.notes.iter().cloned());
        Ok(rep)
    }
}
