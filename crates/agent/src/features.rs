//! Read-only view of what hangs off each sheet, so agents do not unzip the
//! file to look: comments (and threaded comments with their authors), merged
//! ranges, conditional formats with their rules and look, data validations,
//! hyperlinks, tables, charts with their series ranges, pivot tables, frozen
//! panes, autofilter, protection, and every defined name (print areas too).

use crate::meta::Meta;
use crate::util::{quote_sheet, truncate, R};
use serde_json::{json, Map, Value};
use xle_core::rels::{parse_rels, rels_path_for, resolve_target};
use xle_core::xml::{collect_text, unescape, Tok, TokKind, Tokenizer};
use xle_core::{CellRef, Range, SheetKind, Styles, Workbook};

pub const KINDS: &[&str] = &[
    "comments",
    "merged",
    "cond_formats",
    "validations",
    "links",
    "tables",
    "charts",
    "images",
    "pivots",
    "sheet",
    "names",
];

fn s_attr(x: &[u8], t: &Tok, k: &[u8]) -> Option<String> {
    t.attr(x, k).map(|v| unescape(v).into_owned())
}

fn rels(wb: &mut Workbook, part: &str) -> Vec<xle_core::rels::Relationship> {
    match wb.read_part(&rels_path_for(part)) {
        Ok(Some(x)) => parse_rels(&x).unwrap_or_default(),
        _ => vec![],
    }
}

/// Merged ranges declared on a sheet part.
pub fn merged(xml: &[u8]) -> Vec<Range> {
    let tail = match memchr::memmem::rfind(xml, b"sheetData>") {
        Some(p) => &xml[p..],
        None => xml,
    };
    let mut out = vec![];
    let mut tz = Tokenizer::new(tail);
    while let Ok(Some(t)) = tz.next_tok() {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(tail) == b"mergeCell" {
            if let Some(r) = s_attr(tail, &t, b"ref").and_then(|r| Range::parse(&r)) {
                out.push(r);
            }
        }
    }
    out
}

/// Comments on a sheet: (cell, author, text). Threaded comments are preferred
/// (with replies) when the sheet has them.
pub fn comments(wb: &mut Workbook, part: &str) -> R<Vec<(CellRef, String, String)>> {
    let mut legacy = vec![];
    let mut threaded = vec![];
    let persons = {
        let wbp = wb.workbook_part().to_string();
        let mut m = std::collections::HashMap::new();
        for r in rels(wb, &wbp).into_iter().filter(|r| r.rel_type.ends_with("/person") && !r.external) {
            if let Some(x) = wb.read_part(&resolve_target(&wbp, &r.target))? {
                let mut tz = Tokenizer::new(&x);
                while let Some(t) = tz.next_tok()? {
                    if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&x) == b"person" {
                        if let (Some(id), Some(n)) = (s_attr(&x, &t, b"id"), s_attr(&x, &t, b"displayName")) {
                            m.insert(id, n);
                        }
                    }
                }
            }
        }
        m
    };
    for r in rels(wb, part).into_iter().filter(|r| !r.external) {
        let p = resolve_target(part, &r.target);
        if r.rel_type.ends_with("/comments") {
            let Some(x) = wb.read_part(&p)? else { continue };
            let mut authors = vec![];
            let mut tz = Tokenizer::new(&x);
            while let Some(t) = tz.next_tok()? {
                if t.kind != TokKind::Start {
                    continue;
                }
                match t.local(&x) {
                    b"author" => authors.push(collect_text(&mut tz, &x, &[])?),
                    b"comment" => {
                        let at = s_attr(&x, &t, b"ref").and_then(|r| CellRef::parse(&r).ok());
                        let a = s_attr(&x, &t, b"authorId").and_then(|v| v.parse::<usize>().ok());
                        let text = collect_text(&mut tz, &x, &[b"rPh"])?;
                        if let Some(at) = at {
                            legacy.push((at, a.and_then(|i| authors.get(i).cloned()).unwrap_or_default(), text));
                        }
                    }
                    _ => {}
                }
            }
        } else if r.rel_type.ends_with("/threadedComment") {
            let Some(x) = wb.read_part(&p)? else { continue };
            let mut tz = Tokenizer::new(&x);
            while let Some(t) = tz.next_tok()? {
                if t.kind == TokKind::Start && t.local(&x) == b"threadedComment" {
                    let at = s_attr(&x, &t, b"ref").and_then(|r| CellRef::parse(&r).ok());
                    let who = s_attr(&x, &t, b"personId").and_then(|id| persons.get(&id).cloned()).unwrap_or_default();
                    let reply = t.attr(&x, b"parentId").is_some();
                    let mut text = String::new();
                    while let Some(u) = tz.next_tok()? {
                        match u.kind {
                            TokKind::Start if u.local(&x) == b"text" => text = collect_text(&mut tz, &x, &[])?,
                            TokKind::Start => {
                                tz.skip_to_end()?;
                            }
                            TokKind::End if u.local(&x) == b"threadedComment" => break,
                            _ => {}
                        }
                    }
                    if let Some(at) = at {
                        let who = if reply { format!("{who} (reply)") } else { who };
                        threaded.push((at, who, text));
                    }
                }
            }
        }
    }
    if !threaded.is_empty() {
        // Keep legacy notes on cells without a thread.
        let cells: std::collections::HashSet<CellRef> = threaded.iter().map(|c| c.0).collect();
        threaded.extend(legacy.into_iter().filter(|c| !cells.contains(&c.0)));
        threaded.sort_by_key(|c| c.0);
        return Ok(threaded);
    }
    legacy.sort_by_key(|c| c.0);
    Ok(legacy)
}

/// Texts of the `want` descendants of the element whose Start was just consumed.
fn texts_until(tz: &mut Tokenizer, x: &[u8], end: &[u8], want: &[&[u8]]) -> R<Vec<(String, String)>> {
    let mut out = vec![];
    let mut depth = 1;
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start => {
                let l = t.local(x).to_vec();
                if want.contains(&l.as_slice()) {
                    out.push((String::from_utf8_lossy(&l).into_owned(), collect_text(tz, x, &[])?));
                } else {
                    depth += 1;
                }
            }
            TokKind::End => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    let _ = end;
    Ok(out)
}

/// Conditional formats, data validations, hyperlinks, panes, autofilter,
/// protection, from a sheet part.
fn sheet_bits(
    wb: &mut Workbook,
    part: &str,
    styles: &Styles,
    out: &mut Map<String, Value>,
    want: &dyn Fn(&str) -> bool,
) -> R<()> {
    let Some(xml) = wb.read_part(part)? else { return Ok(()) };
    let start = memchr::memmem::rfind(&xml, b"sheetData>").unwrap_or(0);
    // sheetViews come before sheetData.
    let mut sheet = Map::new();
    {
        let head_end = memchr::memmem::find(&xml, b"sheetData").unwrap_or(xml.len());
        let head = &xml[..head_end];
        let mut tz = Tokenizer::new(head);
        while let Ok(Some(t)) = tz.next_tok() {
            if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
                continue;
            }
            match t.local(head) {
                b"pane" => {
                    let frozen = matches!(t.attr(head, b"state"), Some(b"frozen") | Some(b"frozenSplit"));
                    if let Some(tl) = s_attr(head, &t, b"topLeftCell") {
                        sheet.insert(if frozen { "frozen_at" } else { "split_at" }.into(), json!(tl));
                    }
                }
                b"sheetView" => {
                    if matches!(t.attr(head, b"rightToLeft"), Some(b"1") | Some(b"true")) {
                        sheet.insert("right_to_left".into(), json!(true));
                    }
                }
                b"tabColor" => {
                    if let Some(c) = s_attr(head, &t, b"rgb") {
                        sheet.insert("tab_color".into(), json!(c));
                    }
                }
                _ => {}
            }
        }
    }
    // Hidden columns (<cols>, before sheetData) and hidden rows (row tags in sheetData).
    {
        let head_end = memchr::memmem::find(&xml, b"sheetData").unwrap_or(xml.len());
        let span = |a: u32, b: u32, letters: bool| {
            let f = |n: u32| if letters { xle_core::cellref::col_to_letters(n) } else { n.to_string() };
            if a == b {
                f(a)
            } else {
                format!("{}:{}", f(a), f(b))
            }
        };
        let mut cols = vec![];
        let head = &xml[..head_end];
        let mut tz = Tokenizer::new(head);
        while let Ok(Some(t)) = tz.next_tok() {
            if matches!(t.kind, TokKind::Start | TokKind::Empty)
                && t.local(head) == b"col"
                && matches!(t.attr(head, b"hidden"), Some(b"1") | Some(b"true"))
            {
                let n = |k: &[u8]| t.attr(head, k).and_then(|v| std::str::from_utf8(v).ok()?.parse::<u32>().ok());
                if let (Some(a), Some(b)) = (n(b"min"), n(b"max")) {
                    cols.push(span(a, b, true));
                }
            }
        }
        let mut rows: Vec<(u32, u32)> = vec![];
        let body = &xml[head_end..start.max(head_end)];
        let mut tz = Tokenizer::new(body);
        while let Ok(Some(t)) = tz.next_tok() {
            if matches!(t.kind, TokKind::Start | TokKind::Empty)
                && t.local(body) == b"row"
                && matches!(t.attr(body, b"hidden"), Some(b"1") | Some(b"true"))
            {
                if let Some(r) = t.attr(body, b"r").and_then(|v| std::str::from_utf8(v).ok()?.parse::<u32>().ok()) {
                    match rows.last_mut() {
                        Some(last) if last.1 + 1 == r => last.1 = r,
                        _ => rows.push((r, r)),
                    }
                }
            }
        }
        if !cols.is_empty() && want("sheet") {
            sheet.insert("hidden_columns".into(), json!(cols.join(", ")));
        }
        if !rows.is_empty() && want("sheet") {
            let v: Vec<String> = rows.iter().map(|(a, b)| span(*a, *b, false)).collect();
            sheet.insert("hidden_rows".into(), json!(v.join(", ")));
        }
    }
    let x = &xml[start..];
    let mut cfs = vec![];
    let mut dvs = vec![];
    let mut links = vec![];
    let srels = rels(wb, part);
    let mut tz = Tokenizer::new(x);
    let mut cf_sqref: Option<String> = None;
    let mut x14_rules: Vec<Map<String, Value>> = vec![];
    while let Some(t) = tz.next_tok()? {
        if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
            if t.kind == TokKind::End && t.local(x) == b"conditionalFormatting" && !x14_rules.is_empty() {
                // x14 conditional formatting: sqref comes after the rules.
                let sq = cf_sqref.take().unwrap_or_default();
                for mut r in std::mem::take(&mut x14_rules) {
                    r.insert("range".into(), json!(sq));
                    cfs.push(Value::Object(r));
                }
            }
            continue;
        }
        let local = t.local(x).to_vec();
        let is_x14 = t.qname(x).starts_with(b"x14:");
        match local.as_slice() {
            b"autoFilter" if !is_x14 => {
                if let Some(r) = s_attr(x, &t, b"ref") {
                    sheet.insert("autofilter".into(), json!(r));
                }
            }
            b"sheetProtection" => {
                if !matches!(t.attr(x, b"sheet"), Some(b"0") | Some(b"false")) {
                    sheet.insert("protected".into(), json!(true));
                }
            }
            b"conditionalFormatting" if !is_x14 => {
                cf_sqref = s_attr(x, &t, b"sqref");
            }
            b"conditionalFormatting" => {
                cf_sqref = None;
            }
            b"cfRule" => {
                let mut r = Map::new();
                if let Some(sq) = &cf_sqref {
                    r.insert("range".into(), json!(sq));
                }
                for k in ["type", "operator", "text", "timePeriod", "rank", "percent", "bottom", "aboveAverage"] {
                    if let Some(v) = s_attr(x, &t, k.as_bytes()) {
                        r.insert(k.into(), json!(v));
                    }
                }
                if let Some(d) = s_attr(x, &t, b"dxfId").and_then(|v| v.parse::<u32>().ok()) {
                    let desc = styles.describe_dxf(d);
                    if !desc.is_empty() {
                        r.insert("look".into(), json!(desc.join(", ")));
                    }
                }
                if matches!(t.attr(x, b"stopIfTrue"), Some(b"1")) {
                    r.insert("stop_if_true".into(), json!(true));
                }
                if t.kind == TokKind::Start {
                    let mut formulas = vec![];
                    let mut extra = vec![];
                    let mut depth = 1;
                    while let Some(u) = tz.next_tok()? {
                        match u.kind {
                            TokKind::Start | TokKind::Empty => {
                                let l = u.local(x);
                                if u.kind == TokKind::Start && (l == b"formula" || l == b"f") {
                                    formulas.push(format!("={}", collect_text(&mut tz, x, &[])?));
                                    continue;
                                }
                                if matches!(l, b"colorScale" | b"dataBar" | b"iconSet") {
                                    extra.push(String::from_utf8_lossy(l).into_owned());
                                    if let Some(v) = s_attr(x, &u, b"iconSet") {
                                        extra.push(v);
                                    }
                                }
                                if l == b"color" {
                                    if let Some(c) = s_attr(x, &u, b"rgb") {
                                        extra.push(format!("#{}", c.get(2..).unwrap_or(&c)));
                                    }
                                }
                                if u.kind == TokKind::Start {
                                    depth += 1;
                                }
                            }
                            TokKind::End => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    if !formulas.is_empty() {
                        r.insert("formulas".into(), json!(formulas));
                    }
                    if !extra.is_empty() {
                        r.insert("look".into(), json!(extra.join(" ")));
                    }
                }
                if is_x14 {
                    r.remove("range");
                    x14_rules.push(r);
                } else {
                    cfs.push(Value::Object(r));
                }
            }
            b"sqref" if t.kind == TokKind::Start => {
                // x14 `xm:sqref` (conditional formats and validations).
                let sq = collect_text(&mut tz, x, &[])?;
                if !x14_rules.is_empty() {
                    cf_sqref = Some(sq);
                } else if let Some(Value::Object(last)) = dvs.last_mut() {
                    if last.get("range").is_none() {
                        last.insert("range".into(), json!(sq));
                    }
                }
            }
            b"dataValidation" => {
                let mut r = Map::new();
                if let Some(sq) = s_attr(x, &t, b"sqref") {
                    r.insert("range".into(), json!(sq));
                }
                r.insert("type".into(), json!(s_attr(x, &t, b"type").unwrap_or_else(|| "any".into())));
                for k in ["operator", "promptTitle", "prompt", "errorTitle", "error"] {
                    if let Some(v) = s_attr(x, &t, k.as_bytes()) {
                        r.insert(k.into(), json!(truncate(&v, 200)));
                    }
                }
                if matches!(t.attr(x, b"allowBlank"), Some(b"1") | Some(b"true")) {
                    r.insert("allow_blank".into(), json!(true));
                }
                if matches!(t.attr(x, b"showDropDown"), Some(b"1") | Some(b"true")) {
                    r.insert("dropdown_hidden".into(), json!(true));
                }
                if t.kind == TokKind::Start {
                    for (k, v) in
                        texts_until(&mut tz, x, b"dataValidation", &[b"formula1", b"formula2", b"f", b"sqref"])?
                    {
                        match k.as_str() {
                            "sqref" => {
                                r.insert("range".into(), json!(v));
                            }
                            "formula1" | "formula2" if !v.trim().is_empty() => {
                                r.insert(k, json!(v));
                            }
                            "f" => {
                                let key = if r.contains_key("formula1") { "formula2" } else { "formula1" };
                                r.insert(key.into(), json!(v));
                            }
                            _ => {}
                        }
                    }
                }
                dvs.push(Value::Object(r));
            }
            b"hyperlink" => {
                let mut r = Map::new();
                if let Some(v) = s_attr(x, &t, b"ref") {
                    r.insert("cell".into(), json!(v));
                }
                let rid = t.attrs(x).find(|(k, _)| k.ends_with(b":id")).map(|(_, v)| unescape(v).into_owned());
                if let Some(rel) = rid.and_then(|id| srels.iter().find(|r| r.id == id)) {
                    r.insert("target".into(), json!(rel.target));
                }
                if let Some(v) = s_attr(x, &t, b"location") {
                    r.insert("location".into(), json!(v));
                }
                if let Some(v) = s_attr(x, &t, b"display") {
                    r.insert("display".into(), json!(truncate(&v, 80)));
                }
                if let Some(v) = s_attr(x, &t, b"tooltip") {
                    r.insert("tooltip".into(), json!(truncate(&v, 80)));
                }
                links.push(Value::Object(r));
            }
            _ => {}
        }
    }
    if want("cond_formats") && !cfs.is_empty() {
        out.insert("cond_formats".into(), json!(cfs));
    }
    if want("validations") && !dvs.is_empty() {
        out.insert("validations".into(), json!(dvs));
    }
    if want("links") && !links.is_empty() {
        out.insert("links".into(), json!(links));
    }
    if want("sheet") && !sheet.is_empty() {
        out.insert("sheet".into(), Value::Object(sheet));
    }
    Ok(())
}

/// Charts in a drawing part (or a chartsheet's drawing): type, title, anchor, series.
fn charts_in_drawing(wb: &mut Workbook, drawing: &str) -> R<Vec<Value>> {
    let Some(dx) = wb.read_part(drawing)? else { return Ok(vec![]) };
    let drels = rels(wb, drawing);
    let mut out = vec![];
    // Anchors: (from cell, chart rel id) in document order.
    let mut tz = Tokenizer::new(&dx);
    let mut from: Option<(u32, u32)> = None;
    let mut in_from = false;
    let mut col = 0u32;
    let mut row = 0u32;
    let mut cur = String::new();
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start | TokKind::Empty => {
                let l = t.local(&dx);
                match l {
                    b"from" => in_from = true,
                    b"col" | b"row" if in_from && t.kind == TokKind::Start => {
                        cur = String::from_utf8_lossy(l).into_owned();
                    }
                    b"chart" => {
                        let rid =
                            t.attrs(&dx).find(|(k, _)| k.ends_with(b":id")).map(|(_, v)| unescape(v).into_owned());
                        if let Some(rel) = rid.and_then(|id| drels.iter().find(|r| r.id == id)) {
                            let cp = resolve_target(drawing, &rel.target);
                            let mut c = chart_info(wb, &cp)?;
                            if let Some((r, cl)) = from {
                                c.insert("at".into(), json!(CellRef { row: r + 1, col: cl + 1 }.to_a1()));
                            }
                            out.push(Value::Object(c));
                        }
                    }
                    _ => {}
                }
            }
            TokKind::Text if in_from && !cur.is_empty() => {
                let v: u32 =
                    std::str::from_utf8(&dx[t.start..t.end]).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                if cur == "col" {
                    col = v;
                } else {
                    row = v;
                }
            }
            TokKind::End => {
                let l = t.local(&dx);
                if l == b"from" {
                    in_from = false;
                    from = Some((row, col));
                } else if l == b"col" || l == b"row" {
                    cur.clear();
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Pictures in a drawing: name, alt text, top-left cell, size in pixels, media part.
fn images_in_drawing(wb: &mut Workbook, drawing: &str) -> R<Vec<Value>> {
    let Some(dx) = wb.read_part(drawing)? else { return Ok(vec![]) };
    let drels = rels(wb, drawing);
    let mut out = vec![];
    let mut tz = Tokenizer::new(&dx);
    let (mut in_from, mut in_pic) = (false, false);
    let mut cur = String::new();
    let (mut col, mut row) = (0u32, 0u32);
    let mut from: Option<(u32, u32)> = None;
    let mut m = Map::new();
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start | TokKind::Empty => match t.local(&dx) {
                b"from" => in_from = true,
                b"col" | b"row" if in_from && t.kind == TokKind::Start => {
                    cur = String::from_utf8_lossy(t.local(&dx)).into_owned()
                }
                b"pic" => {
                    in_pic = true;
                    m = Map::new();
                    if let Some((r, c)) = from {
                        m.insert("at".into(), json!(CellRef { row: r + 1, col: c + 1 }.to_a1()));
                    }
                }
                b"cNvPr" if in_pic => {
                    if let Some(n) = s_attr(&dx, &t, b"name") {
                        m.insert("name".into(), json!(n));
                    }
                    if let Some(d) = s_attr(&dx, &t, b"descr").filter(|d| !d.is_empty()) {
                        m.insert("alt".into(), json!(truncate(&d, 120)));
                    }
                }
                b"blip" if in_pic => {
                    let rid = t.attrs(&dx).find(|(k, _)| k.ends_with(b":embed")).map(|(_, v)| unescape(v).into_owned());
                    if let Some(rel) = rid.and_then(|id| drels.iter().find(|r| r.id == id)) {
                        let target =
                            if rel.external { rel.target.clone() } else { resolve_target(drawing, &rel.target) };
                        m.insert("media".into(), json!(target));
                    }
                }
                b"ext" if in_pic && !m.contains_key("width") => {
                    let n = |k: &[u8]| t.attr(&dx, k).and_then(|v| std::str::from_utf8(v).ok()?.parse::<u64>().ok());
                    if let (Some(cx), Some(cy)) = (n(b"cx"), n(b"cy")) {
                        if cx > 0 && cy > 0 {
                            m.insert("width".into(), json!((cx as f64 / 9525.0).round() as u64));
                            m.insert("height".into(), json!((cy as f64 / 9525.0).round() as u64));
                        }
                    }
                }
                _ => {}
            },
            TokKind::Text if in_from && !cur.is_empty() => {
                let v: u32 =
                    std::str::from_utf8(&dx[t.start..t.end]).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                if cur == "col" {
                    col = v;
                } else {
                    row = v;
                }
            }
            TokKind::End => match t.local(&dx) {
                b"from" => {
                    in_from = false;
                    from = Some((row, col));
                }
                b"col" | b"row" => cur.clear(),
                b"pic" => {
                    in_pic = false;
                    out.push(Value::Object(std::mem::take(&mut m)));
                }
                _ => {}
            },
            _ => {}
        }
    }
    Ok(out)
}

fn chart_info(wb: &mut Workbook, part: &str) -> R<Map<String, Value>> {
    let mut m = Map::new();
    let Some(x) = wb.read_part(part)? else { return Ok(m) };
    let mut types = vec![];
    let mut series = vec![];
    let mut title: Option<String> = None;
    let mut tz = Tokenizer::new(&x);
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start | TokKind::Empty => {
                let l = t.local(&x).to_vec();
                let ls = String::from_utf8_lossy(&l).into_owned();
                if ls.ends_with("Chart") && ls != "chart" && t.kind == TokKind::Start && ls != "pivotChart" {
                    types.push(ls.trim_end_matches("Chart").to_string());
                }
                if l == b"title" && t.kind == TokKind::Start && series.is_empty() && title.is_none() {
                    let parts = texts_until(&mut tz, &x, b"title", &[b"t", b"f"])?;
                    let s: String =
                        parts.iter().map(|(k, v)| if k == "f" { format!("={v}") } else { v.clone() }).collect();
                    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !s.is_empty() {
                        title = Some(truncate(&s, 80));
                    }
                    continue;
                }
                if l == b"ser" && t.kind == TokKind::Start {
                    let mut ser = Map::new();
                    let mut role = String::new();
                    let mut depth = 1;
                    while let Some(u) = tz.next_tok()? {
                        match u.kind {
                            TokKind::Start => {
                                let ul = u.local(&x);
                                match ul {
                                    b"tx" => role = "name".into(),
                                    b"cat" | b"xVal" => role = "categories".into(),
                                    b"val" | b"yVal" => role = "values".into(),
                                    b"bubbleSize" => role = "sizes".into(),
                                    b"f" => {
                                        let f = collect_text(&mut tz, &x, &[])?;
                                        if !role.is_empty() && !ser.contains_key(&role) {
                                            ser.insert(role.clone(), json!(f));
                                        }
                                        continue;
                                    }
                                    b"v" if role == "name" && !ser.contains_key("name") => {
                                        let v = collect_text(&mut tz, &x, &[])?;
                                        ser.insert("name".into(), json!(v));
                                        continue;
                                    }
                                    _ => {}
                                }
                                depth += 1;
                            }
                            TokKind::End => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                                let ul = u.local(&x);
                                if matches!(ul, b"tx" | b"cat" | b"xVal" | b"val" | b"yVal" | b"bubbleSize") {
                                    role.clear();
                                }
                            }
                            _ => {}
                        }
                    }
                    series.push(Value::Object(ser));
                }
            }
            _ => {}
        }
    }
    m.insert("part".into(), json!(part));
    if !types.is_empty() {
        types.dedup();
        m.insert("type".into(), json!(types.join("+")));
    }
    if let Some(t) = title {
        m.insert("title".into(), json!(t));
    }
    m.insert("series".into(), json!(series));
    Ok(m)
}

fn pivots_on(wb: &mut Workbook, part: &str) -> R<Vec<Value>> {
    let mut out = vec![];
    let caches = wb.pivot_caches()?;
    for r in rels(wb, part).into_iter().filter(|r| r.rel_type.ends_with("/pivotTable") && !r.external) {
        let p = resolve_target(part, &r.target);
        let Some(x) = wb.read_part(&p)? else { continue };
        let mut m = Map::new();
        let mut tz = Tokenizer::new(&x);
        while let Some(t) = tz.next_tok()? {
            if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
                continue;
            }
            match t.local(&x) {
                b"pivotTableDefinition" => {
                    if let Some(n) = s_attr(&x, &t, b"name") {
                        m.insert("name".into(), json!(n));
                    }
                }
                b"location" => {
                    if let Some(n) = s_attr(&x, &t, b"ref") {
                        m.insert("at".into(), json!(n));
                    }
                }
                _ => {}
            }
        }
        // The cache this pivot reads.
        for pr in rels(wb, &p).into_iter().filter(|r| r.rel_type.ends_with("/pivotCacheDefinition")) {
            let cp = resolve_target(&p, &pr.target);
            if let Some(c) = caches.iter().find(|c| c.part == cp) {
                let src = match &c.source {
                    xle_core::PivotSource::Range { sheet, range } => {
                        format!("{}!{}", quote_sheet(sheet), range.to_a1())
                    }
                    xle_core::PivotSource::Name(n) => n.clone(),
                    xle_core::PivotSource::Other => "external or other source".into(),
                };
                m.insert("source".into(), json!(src));
                if c.refresh_on_load {
                    m.insert("refresh_on_open".into(), json!(true));
                }
            }
        }
        out.push(Value::Object(m));
    }
    Ok(out)
}

/// Everything above, for one sheet or all of them. `only` limits the kinds.
pub fn features(bytes: &[u8], sheet: Option<&str>, only: &[String]) -> R<Value> {
    let mut wb = Workbook::open(bytes.to_vec())?;
    let meta = Meta::load(&mut wb)?;
    let styles = wb.styles()?;
    for k in only {
        if !KINDS.contains(&k.as_str()) {
            return crate::util::err(format!("unknown kind {k:?}; kinds: {}", KINDS.join(", ")));
        }
    }
    let want = |k: &str| only.is_empty() || only.iter().any(|o| o == k);
    let sheets = wb.sheets().to_vec();
    if let Some(s) = sheet {
        if !sheets.iter().any(|x| x.name.eq_ignore_ascii_case(s)) {
            return crate::util::err(format!("no sheet named {s:?}; sheets: {}", wb.sheet_names().join(", ")));
        }
    }
    let mut out_sheets = vec![];
    for (i, s) in sheets.iter().enumerate() {
        if sheet.is_some_and(|n| !n.eq_ignore_ascii_case(&s.name)) {
            continue;
        }
        let Some(part) = s.part.clone() else { continue };
        let mut m = Map::new();
        m.insert("name".into(), json!(s.name));
        if s.kind == SheetKind::Worksheet {
            sheet_bits(&mut wb, &part, &styles, &mut m, &want)?;
            if want("merged") {
                let xml = wb.read_part(&part)?.unwrap_or_default();
                let mg: Vec<String> = merged(&xml).iter().map(|r| r.to_a1()).collect();
                if !mg.is_empty() {
                    m.insert("merged".into(), json!(mg));
                }
            }
            if want("comments") {
                let mut cs = comments(&mut wb, &part)?;
                if cs.len() > 200 {
                    m.insert("comments_omitted".into(), json!(cs.len() - 200));
                    cs.truncate(200);
                }
                if !cs.is_empty() {
                    let v: Vec<Value> = cs
                        .into_iter()
                        .map(|(at, a, t)| {
                            let mut o = Map::new();
                            o.insert("cell".into(), json!(at.to_a1()));
                            if !a.is_empty() {
                                o.insert("author".into(), json!(a));
                            }
                            o.insert("text".into(), json!(truncate(t.trim(), 500)));
                            Value::Object(o)
                        })
                        .collect();
                    m.insert("comments".into(), json!(v));
                }
            }
            if want("tables") {
                let mut tv = vec![];
                for &ti in &meta.extras[i].tables {
                    let t = &meta.tables[ti];
                    let mut o = Map::new();
                    o.insert("name".into(), json!(t.name));
                    o.insert("ref".into(), json!(t.range.to_a1()));
                    o.insert("columns".into(), json!(t.columns));
                    if t.totals_rows > 0 {
                        o.insert("totals_row".into(), json!(true));
                    }
                    if t.header_rows == 0 {
                        o.insert("no_header_row".into(), json!(true));
                    }
                    tv.push(Value::Object(o));
                }
                // Column formulas and style from the table parts.
                let trels: Vec<String> = rels(&mut wb, &part)
                    .into_iter()
                    .filter(|r| r.rel_type.ends_with("/table") && !r.external)
                    .map(|r| resolve_target(&part, &r.target))
                    .collect();
                for (k, tp) in trels.iter().enumerate() {
                    let Some(x) = wb.read_part(tp)? else { continue };
                    let Some(Value::Object(o)) = tv.get_mut(k) else { continue };
                    let mut tz = Tokenizer::new(&x);
                    let mut col = String::new();
                    let mut calc = Map::new();
                    while let Some(t) = tz.next_tok()? {
                        if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
                            continue;
                        }
                        match t.local(&x) {
                            b"tableColumn" => col = s_attr(&x, &t, b"name").unwrap_or_default(),
                            b"calculatedColumnFormula" if t.kind == TokKind::Start => {
                                calc.insert(col.clone(), json!(format!("={}", collect_text(&mut tz, &x, &[])?)));
                            }
                            b"tableStyleInfo" => {
                                if let Some(n) = s_attr(&x, &t, b"name") {
                                    o.insert("style".into(), json!(n));
                                }
                            }
                            _ => {}
                        }
                    }
                    if !calc.is_empty() {
                        o.insert("column_formulas".into(), Value::Object(calc));
                    }
                }
                if !tv.is_empty() {
                    m.insert("tables".into(), json!(tv));
                }
            }
            if want("pivots") {
                let pv = pivots_on(&mut wb, &part)?;
                if !pv.is_empty() {
                    m.insert("pivots".into(), json!(pv));
                }
            }
        } else if s.kind == SheetKind::Chartsheet {
            m.insert("kind".into(), json!("chartsheet"));
        }
        if want("charts") {
            let mut cv = vec![];
            for r in rels(&mut wb, &part).into_iter().filter(|r| r.rel_type.ends_with("/drawing") && !r.external) {
                cv.extend(charts_in_drawing(&mut wb, &resolve_target(&part, &r.target))?);
            }
            if !cv.is_empty() {
                m.insert("charts".into(), json!(cv));
            }
        }
        if want("images") {
            let mut iv = vec![];
            for r in rels(&mut wb, &part).into_iter().filter(|r| r.rel_type.ends_with("/drawing") && !r.external) {
                iv.extend(images_in_drawing(&mut wb, &resolve_target(&part, &r.target))?);
            }
            if !iv.is_empty() {
                m.insert("images".into(), json!(iv));
            }
        }
        out_sheets.push(Value::Object(m));
    }
    let mut out = Map::new();
    out.insert("sheets".into(), json!(out_sheets));
    if !only.is_empty() {
        out.insert("only".into(), json!(only));
    }
    if want("names") && sheet.is_none() {
        let names: Vec<Value> = meta
            .names
            .iter()
            .map(|n| {
                let mut o = Map::new();
                o.insert("name".into(), json!(n.name));
                o.insert("refers_to".into(), json!(truncate(&format!("={}", n.refers_to), 200)));
                if let Some(s) = &n.scope {
                    o.insert("scope".into(), json!(s));
                }
                if n.hidden {
                    o.insert("hidden".into(), json!(true));
                }
                Value::Object(o)
            })
            .collect();
        if !names.is_empty() {
            out.insert("names".into(), json!(names));
        }
    }
    Ok(Value::Object(out))
}

/// Compact text rendering.
pub fn features_text(v: &Value) -> String {
    let mut s = String::new();
    let line = |o: &Value, keys: &[&str]| -> String {
        keys.iter()
            .filter_map(|k| {
                let x = &o[*k];
                match x {
                    Value::Null => None,
                    Value::String(t) => {
                        Some(if *k == "range" || *k == "cell" { t.clone() } else { format!("{k}: {t}") })
                    }
                    Value::Array(a) => Some(format!(
                        "{k}: {}",
                        a.iter()
                            .map(|e| e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string()))
                            .collect::<Vec<_>>()
                            .join(" | ")
                    )),
                    other => Some(format!("{k}: {other}")),
                }
            })
            .collect::<Vec<_>>()
            .join("; ")
    };
    for sh in v["sheets"].as_array().into_iter().flatten() {
        let mut body = String::new();
        if let Some(o) = sh["sheet"].as_object() {
            let bits: Vec<String> = o
                .iter()
                .map(|(k, v)| format!("{k}={}", v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())))
                .collect();
            body.push_str(&format!("  sheet: {}\n", bits.join(", ")));
        }
        if let Some(a) = sh["merged"].as_array() {
            let l: Vec<&str> = a.iter().filter_map(|x| x.as_str()).collect();
            body.push_str(&format!("  merged ({}): {}\n", l.len(), crate::util::truncate(&l.join(", "), 600)));
        }
        for c in sh["comments"].as_array().into_iter().flatten() {
            let who = c["author"].as_str().map(|a| format!(" [{a}]")).unwrap_or_default();
            body.push_str(&format!(
                "  comment {}{who}: {}\n",
                c["cell"].as_str().unwrap_or(""),
                c["text"].as_str().unwrap_or("").replace('\n', " ")
            ));
        }
        if let Some(n) = sh["comments_omitted"].as_u64() {
            body.push_str(&format!("  …{n} more comments (--json lists the first 200)\n"));
        }
        for c in sh["cond_formats"].as_array().into_iter().flatten() {
            body.push_str(&format!(
                "  cond format {}\n",
                line(c, &["range", "type", "operator", "text", "formulas", "look"])
            ));
        }
        for c in sh["validations"].as_array().into_iter().flatten() {
            body.push_str(&format!(
                "  validation {}\n",
                line(c, &["range", "type", "operator", "formula1", "formula2", "prompt", "error"])
            ));
        }
        for c in sh["links"].as_array().into_iter().flatten() {
            body.push_str(&format!("  link {}\n", line(c, &["cell", "target", "location", "display", "tooltip"])));
        }
        for c in sh["tables"].as_array().into_iter().flatten() {
            let cols: Vec<&str> = c["columns"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
            let mut t = format!(
                "  table {} {}: {}",
                c["name"].as_str().unwrap_or(""),
                c["ref"].as_str().unwrap_or(""),
                cols.join(" | ")
            );
            if let Some(st) = c["style"].as_str() {
                t.push_str(&format!(" (style {st})"));
            }
            if c["totals_row"] == json!(true) {
                t.push_str(" (totals row)");
            }
            if let Some(f) = c["column_formulas"].as_object() {
                let l: Vec<String> = f.iter().map(|(k, v)| format!("{k}: {}", v.as_str().unwrap_or(""))).collect();
                t.push_str(&format!("; column formulas: {}", l.join(", ")));
            }
            body.push_str(&t);
            body.push('\n');
        }
        for c in sh["charts"].as_array().into_iter().flatten() {
            let mut t = format!("  chart {}", c["type"].as_str().unwrap_or("?"));
            if let Some(a) = c["at"].as_str() {
                t.push_str(&format!(" at {a}"));
            }
            if let Some(a) = c["title"].as_str() {
                t.push_str(&format!(" title {a:?}"));
            }
            t.push_str(&format!(" ({})\n", c["part"].as_str().unwrap_or("")));
            for ser in c["series"].as_array().into_iter().flatten() {
                t.push_str(&format!("    series {}\n", line(ser, &["name", "categories", "values", "sizes"])));
            }
            body.push_str(&t);
        }
        for c in sh["images"].as_array().into_iter().flatten() {
            let mut t = format!("  picture {:?}", c["name"].as_str().unwrap_or(""));
            if let Some(a) = c["at"].as_str() {
                t.push_str(&format!(" at {a}"));
            }
            if let (Some(w), Some(h)) = (c["width"].as_u64(), c["height"].as_u64()) {
                t.push_str(&format!(", {w}x{h} px"));
            }
            if let Some(a) = c["alt"].as_str() {
                t.push_str(&format!(", alt {a:?}"));
            }
            if let Some(a) = c["media"].as_str() {
                t.push_str(&format!(" ({a})"));
            }
            body.push_str(&t);
            body.push('\n');
        }
        for c in sh["pivots"].as_array().into_iter().flatten() {
            body.push_str(&format!("  pivot {}\n", line(c, &["name", "at", "source", "refresh_on_open"])));
        }
        let name = sh["name"].as_str().unwrap_or("");
        if body.is_empty() {
            let none = match v["only"].as_array() {
                Some(k) => format!(
                    "no {}",
                    k.iter().filter_map(|x| x.as_str()).map(|x| x.replace('_', " ")).collect::<Vec<_>>().join(", ")
                ),
                None => "nothing besides cells".into(),
            };
            s.push_str(&format!("- {}: {none}\n", quote_sheet(name)));
        } else {
            s.push_str(&format!("- {}\n{body}", quote_sheet(name)));
        }
    }
    if let Some(names) = v["names"].as_array() {
        s.push_str("names:\n");
        for n in names {
            let scope = n["scope"].as_str().map(|x| format!(" [{x}]")).unwrap_or_default();
            let hidden = if n["hidden"] == json!(true) { " (hidden)" } else { "" };
            s.push_str(&format!(
                "  {}{scope}{hidden} {}\n",
                n["name"].as_str().unwrap_or(""),
                n["refers_to"].as_str().unwrap_or("")
            ));
        }
    }
    s
}

/// Raw XML, read-only: the part list, a part's text (paged), or the `<c>`
/// elements of some cells as stored. For the rare question the structured
/// reads do not answer; nothing is ever written.
pub fn raw_xml(bytes: &[u8], what: Option<&str>, sheet: Option<&str>, offset: usize, max_chars: usize) -> R<Value> {
    let mut wb = Workbook::open(bytes.to_vec())?;
    let Some(what) = what.filter(|w| !w.trim().is_empty()) else {
        let mut parts = vec![];
        for p in wb.part_names() {
            let n = wb.read_part(&p)?.map(|x| x.len()).unwrap_or(0);
            parts.push(json!({"part": p, "bytes": n}));
        }
        return Ok(json!({"parts": parts}));
    };
    let names = wb.part_names();
    let part = names.iter().find(|p| p.as_str() == what || p.eq_ignore_ascii_case(what.trim_start_matches('/')));
    if let Some(p) = part.cloned() {
        let x = wb.read_part(&p)?.unwrap_or_default();
        let text = String::from_utf8_lossy(&x);
        let total = text.chars().count();
        let chunk: String = text.chars().skip(offset).take(max_chars).collect();
        let mut v = json!({"part": p, "chars": total, "offset": offset, "text": chunk});
        if offset + max_chars < total {
            v["next_offset"] = json!(offset + max_chars);
        }
        return Ok(v);
    }
    // Cells: Sheet!A1:B3 or A1 on --sheet.
    let meta = Meta::load(&mut wb)?;
    let res = crate::read::resolve(&mut wb, &meta, what, sheet).map_err(|e| {
        crate::util::E(format!("{what:?} is neither a part name (see `xle xml FILE` for the list) nor cells: {e}"))
    })?;
    let r = res.range;
    if (r.last.row - r.first.row + 1) as u64 * (r.last.col - r.first.col + 1) as u64 > 200 {
        return crate::util::err("name at most 200 cells");
    }
    let part = wb.sheets().iter().find(|s| s.name == res.sheet).and_then(|s| s.part.clone()).unwrap_or_default();
    let x = wb.read_part(&part)?.unwrap_or_default();
    let mut cells = Map::new();
    for (at, s, e) in wb.cell_spans(&res.sheet)? {
        if r.contains(at) {
            cells.insert(at.to_a1(), json!(String::from_utf8_lossy(&x[s..e])));
        }
    }
    Ok(json!({"part": part, "cells": cells}))
}

pub fn raw_xml_text(v: &Value) -> String {
    if let Some(ps) = v["parts"].as_array() {
        return ps.iter().map(|p| format!("{} ({} bytes)\n", p["part"].as_str().unwrap_or(""), p["bytes"])).collect();
    }
    if let Some(c) = v["cells"].as_object() {
        let mut s = format!("{}:\n", v["part"].as_str().unwrap_or(""));
        if c.is_empty() {
            s.push_str("  (no cell elements there)\n");
        }
        for (k, x) in c {
            s.push_str(&format!("  {k}: {}\n", x.as_str().unwrap_or("")));
        }
        return s;
    }
    let mut s = v["text"].as_str().unwrap_or("").to_string();
    if let Some(n) = v["next_offset"].as_u64() {
        s.push_str(&format!("\n… truncated ({} chars in all); next: offset {n}\n", v["chars"]));
    } else {
        s.push('\n');
    }
    s
}
