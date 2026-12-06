//! `find`: rows that contain every search term, streamed one row at a time so it works on
//! sheets with hundreds of thousands of rows. A term matches a cell when it is a case-insensitive
//! substring of its text, or equals its number (`2015` matches 2015 and "2015"). Each hit shows the
//! row's cells labelled with the sheet's header row, so a lookup needs no second read.

use crate::util::{quote_sheet, truncate, R};
use serde_json::{json, Value};
use xle_core::cellref::col_to_letters;
use xle_core::{Cell, CellValue, SheetKind, Workbook};

fn cell_text(c: &Cell) -> String {
    match &c.value {
        CellValue::String(s) => s.clone(),
        CellValue::Number(n) => crate::util::num(*n).to_string(),
        CellValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        CellValue::Error(e) => e.clone(),
        CellValue::Empty => c.formula.as_ref().map(|f| format!("={f}")).unwrap_or_default(),
    }
}

/// Cell text as a person reads it: date-formatted numbers as ISO dates, like `read`.
fn shown_text(c: &Cell, meta: Option<&crate::meta::Meta>) -> String {
    if let (CellValue::Number(n), Some(m)) = (&c.value, meta) {
        if m.is_date_style(c.style) {
            if let Some(d) = crate::util::serial_to_iso(*n, m.date1904) {
                return d;
            }
        }
    }
    cell_text(c)
}

fn term_matches(term: &str, lower: &str, c: &Cell) -> bool {
    if let (Ok(t), CellValue::Number(n)) = (term.trim().parse::<f64>(), &c.value) {
        if (t - n).abs() <= 1e-9 * t.abs().max(1.0) {
            return true;
        }
    }
    match &c.value {
        CellValue::String(s) => s.to_lowercase().contains(lower),
        _ => false,
    }
}

pub fn find(bytes: &[u8], terms: &[String], sheet: Option<&str>, max: usize) -> R<Value> {
    if terms.is_empty() {
        return crate::util::err("find needs at least one search term");
    }
    let mut w = Workbook::open(bytes.to_vec())?;
    let meta = crate::meta::Meta::load(&mut w).ok();
    let lowers: Vec<String> = terms.iter().map(|t| t.to_lowercase()).collect();
    let sheets: Vec<String> = w
        .sheets()
        .iter()
        .filter(|s| s.kind == SheetKind::Worksheet && sheet.is_none_or(|n| n.eq_ignore_ascii_case(&s.name)))
        .map(|s| s.name.clone())
        .collect();
    if sheets.is_empty() {
        return crate::util::err(format!("no worksheet named {:?}", sheet.unwrap_or("")));
    }
    let mut hits = vec![];
    let mut total = 0usize;
    let mut per_sheet = serde_json::Map::new();
    for name in &sheets {
        let mut header: Option<(u32, Vec<(u32, String)>)> = None;
        let mut n = 0usize;
        w.for_each_row(name, &mut |row, cells| {
            if header.is_none()
                && cells.len() >= 2
                && cells.iter().any(|(_, c)| matches!(c.value, CellValue::String(_)))
            {
                header = Some((row, cells.iter().map(|(col, c)| (*col, cell_text(c))).collect()));
            }
            let all = terms.iter().zip(&lowers).all(|(t, l)| cells.iter().any(|(_, c)| term_matches(t, l, c)));
            if all {
                n += 1;
                total += 1;
                if hits.len() < max {
                    let label = |col: u32| -> String {
                        header
                            .as_ref()
                            .filter(|(hr, _)| *hr != row)
                            .and_then(|(_, h)| h.iter().find(|(c, _)| *c == col).map(|(_, t)| t.clone()))
                            .map(|t| format!("{}({})", col_to_letters(col), truncate(t.trim(), 24)))
                            .unwrap_or_else(|| col_to_letters(col))
                    };
                    let matched: Vec<String> = cells
                        .iter()
                        .filter(|(_, c)| terms.iter().zip(&lowers).any(|(t, l)| term_matches(t, l, c)))
                        .map(|(col, _)| format!("{}{row}", col_to_letters(*col)))
                        .collect();
                    let shown: Vec<Value> = cells
                        .iter()
                        .take(40)
                        .map(|(col, c)| json!({"col": label(*col), "value": truncate(&shown_text(c, meta.as_ref()), 60)}))
                        .collect();
                    let mut hit = json!({
                        "sheet": name,
                        "row": row,
                        "matched": matched,
                        "cells": shown,
                        "more_cells": cells.len().saturating_sub(40),
                    });
                    // A table's header or totals row is not a data row: say so, so it is not counted.
                    if let Some(role) = meta.as_ref().and_then(|m| table_row_role(m, name, row)) {
                        hit["role"] = json!(role);
                    }
                    hits.push(hit);
                }
            }
            total < 100_000
        })?;
        if n > 0 {
            per_sheet.insert(name.clone(), json!(n));
        }
    }
    Ok(json!({"terms": terms, "rows_found": total, "by_sheet": per_sheet, "rows": hits,
        "note": if total > hits.len() { "more rows match: add a term or raise --max-cells" } else { "" }}))
}

fn table_row_role(meta: &crate::meta::Meta, sheet: &str, row: u32) -> Option<String> {
    meta.tables.iter().filter(|t| t.sheet == sheet).find_map(|t| {
        if t.header_rows > 0 && row == t.range.first.row {
            Some(format!("header row of table {}", t.name))
        } else if t.totals_rows > 0 && row == t.range.last.row {
            Some(format!("totals row of table {}", t.name))
        } else {
            None
        }
    })
}

pub fn find_text(v: &Value) -> String {
    let mut s = format!(
        "find {}: {} row(s)",
        v["terms"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| format!("{:?}", t.as_str().unwrap_or("")))
            .collect::<Vec<_>>()
            .join(" "),
        v["rows_found"]
    );
    if let Some(o) = v["by_sheet"].as_object().filter(|o| o.len() > 1) {
        s.push_str(&format!(
            " ({})",
            o.iter().map(|(k, n)| format!("{}: {n}", quote_sheet(k))).collect::<Vec<_>>().join(", ")
        ));
    }
    s.push('\n');
    for h in v["rows"].as_array().into_iter().flatten() {
        let cells: Vec<String> = h["cells"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| format!("{}={}", c["col"].as_str().unwrap_or(""), c["value"].as_str().unwrap_or("")))
            .collect();
        let more = h["more_cells"].as_u64().filter(|m| *m > 0).map(|m| format!(" …+{m}")).unwrap_or_default();
        let role = h["role"].as_str().map(|r| format!("; {r}")).unwrap_or_default();
        s.push_str(&format!(
            "{}!{} (matched {}{role}): {}{more}\n",
            quote_sheet(h["sheet"].as_str().unwrap_or("")),
            h["row"],
            h["matched"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(","),
            cells.join(" | ")
        ));
    }
    if let Some(n) = v["note"].as_str().filter(|n| !n.is_empty()) {
        s.push_str(&format!("note: {n}\n"));
    }
    s
}
