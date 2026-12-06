//! Workbooks from scratch and sheet layout: `xle new`, column widths and
//! autofit, frozen panes, merged cells.

use crate::util::{err, quote_sheet, E, R};
use serde_json::{json, Value};
use xle_core::{CellRef, CellValue, ColChange, Range, Workbook};

/// A new workbook with `sheets` (default: one sheet named Sheet1), then `edits`
/// applied (bare A1 cells go to the first sheet). Returns (blank bytes, new bytes, report).
pub fn create(sheets: &[String], edits: &[crate::edit::EditSpec]) -> R<(Vec<u8>, Vec<u8>, Value)> {
    let names: Vec<&str> = if sheets.is_empty() { vec!["Sheet1"] } else { sheets.iter().map(String::as_str).collect() };
    let blank = xle_core::blank_xlsx(&names)?;
    let mut report = json!({"created": names, "cells_set": 0, "changes": []});
    if edits.is_empty() {
        return Ok((blank.clone(), blank, report));
    }
    let edits: Vec<crate::edit::EditSpec> = edits
        .iter()
        .map(|e| crate::edit::EditSpec { sheet: e.sheet.clone().or_else(|| Some(names[0].to_string())), ..e.clone() })
        .collect();
    let (bytes, r) = crate::apply(&blank, &edits, true)?;
    for k in ["cells_set", "changes", "changes_omitted", "cells_styled", "styles", "notes"] {
        if let Some(x) = r.get(k) {
            report[k] = x.clone();
        }
    }
    Ok((blank, bytes, report))
}

/// Sheet name as stored (case-insensitive lookup), or the default sheet.
fn sheet_name(wb: &Workbook, sheet: Option<&str>) -> R<String> {
    match sheet {
        Some(s) => wb
            .sheet_names()
            .into_iter()
            .find(|x| x.eq_ignore_ascii_case(s))
            .ok_or_else(|| E(format!("no sheet named {s:?}; sheets: {}", wb.sheet_names().join(", ")))),
        None => crate::read::default_sheet(wb),
    }
}

/// `Sheet!B:D`, `B:D`, `B`, `Sheet!B2:D9` (columns of a range) -> (sheet, c1, c2, rows of the range if given).
type ColsSpec = (Option<String>, u32, u32, Option<(u32, u32)>);

fn parse_cols(spec: &str, sheet: Option<&str>) -> R<ColsSpec> {
    let (sh, area) = match crate::util::split_sheet(spec) {
        Some((s, a)) => (Some(s), a),
        None => (sheet.map(str::to_string), spec.trim().to_string()),
    };
    let area = area.replace('$', "").to_ascii_uppercase();
    let (a, b) = area.split_once(':').unwrap_or((&area, &area));
    let col = |x: &str| {
        (!x.is_empty() && x.len() <= 3 && x.chars().all(|c| c.is_ascii_alphabetic()))
            .then(|| xle_core::cellref::col_of(x.as_bytes()))
            .flatten()
    };
    if let (Some(x), Some(y)) = (col(a), col(b)) {
        return Ok((sh, x.min(y), x.max(y), None));
    }
    if let Some(r) = crate::util::parse_area(&area).filter(|_| a.chars().any(|c| c.is_ascii_alphabetic())) {
        return Ok((sh, r.first.col, r.last.col, Some((r.first.row, r.last.row))));
    }
    err(format!("{spec:?}: expected columns (Sales!B:D, B, C:C) or a range (A1:F20)"))
}

/// Approximate display width (characters) of a cell's value.
fn text_width(c: &xle_core::Cell, meta: &crate::meta::Meta) -> f64 {
    let code = meta.numfmt_code(c.style).unwrap_or_default();
    let n = match &c.value {
        CellValue::Empty => 0.0,
        CellValue::String(s) => s.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f64,
        CellValue::Bool(_) => 5.0,
        CellValue::Error(e) => e.len() as f64,
        CellValue::Number(x) => {
            if meta.is_date_style(c.style) {
                code.len().clamp(8, 19) as f64
            } else {
                let decimals = code.split('.').nth(1).map(|d| d.chars().take_while(|c| *c == '0').count());
                let mut s = match decimals {
                    Some(d) => format!("{:.*}", d, x),
                    None if code.is_empty() || code.eq_ignore_ascii_case("general") => {
                        crate::util::num(*x).to_string().chars().take(11).collect()
                    }
                    None => format!("{:.0}", x),
                };
                if code.contains(',') {
                    let int = s.split('.').next().unwrap_or("").trim_start_matches('-').len();
                    s.push_str(&",".repeat(int.saturating_sub(1) / 3));
                }
                let extra = code.chars().filter(|c| matches!(c, '%' | '$' | '€' | '£' | '(')).count();
                (s.chars().count() + extra) as f64
            }
        }
    };
    n
}

/// Set column widths, autofit them, or hide/unhide them.
pub fn columns(
    bytes: &[u8],
    targets: &[String],
    sheet: Option<&str>,
    width: Option<f64>,
    autofit: bool,
    hidden: Option<bool>,
) -> R<(Vec<u8>, Value)> {
    if targets.is_empty() {
        return err("give the columns, e.g. 'Sales!B:D' or A:F");
    }
    if width.is_none() && !autofit && hidden.is_none() {
        return err("give --width N, --autofit, --hide or --unhide");
    }
    if width.is_some() && autofit {
        return err("--width and --autofit are alternatives; give one");
    }
    let mut d = crate::Doc::open(bytes.to_vec())?;
    let mut done = vec![];
    for t in targets {
        let (sh, c1, c2, rows) = parse_cols(t, sheet)?;
        let s = sheet_name(&d.wb, sh.as_deref())?;
        let span = |a: u32, b: u32| {
            if a == b {
                xle_core::cellref::col_to_letters(a)
            } else {
                format!("{}:{}", xle_core::cellref::col_to_letters(a), xle_core::cellref::col_to_letters(b))
            }
        };
        if autofit {
            let used = crate::read::used_range(&mut d.wb, &s)?;
            let (r1, r2) = match (rows, used) {
                (Some(r), _) => r,
                (None, Some(u)) => (u.first.row, u.last.row),
                (None, None) => (1, 1),
            };
            let merged = d.wb.merged(&s)?;
            let range = Range { first: CellRef { row: r1, col: c1 }, last: CellRef { row: r2, col: c2 } };
            let cells = d.wb.cells_in(&s, range)?;
            let styles = d.wb.styles()?;
            let mut best = vec![0f64; (c2 - c1 + 1) as usize];
            for (at, c) in &cells {
                // Merged cells span several columns; Excel's autofit ignores them too.
                if merged.iter().any(|m| m.contains(*at) && m.first.col != m.last.col) {
                    continue;
                }
                let mut w = text_width(c, &d.meta);
                if let Some(x) = c.style.and_then(|s| styles.xfs.get(s as usize)) {
                    if let Some(f) = styles.fonts.get(x.font as usize) {
                        if f.bold {
                            w *= 1.1;
                        }
                        if let Some(sz) = f.size.filter(|s| *s > 0.0) {
                            w *= sz / 11.0;
                        }
                    }
                }
                let i = (at.col - c1) as usize;
                best[i] = best[i].max(w);
            }
            let mut widths = vec![];
            for (i, b) in best.iter().enumerate() {
                let col = c1 + i as u32;
                let ch = if *b == 0.0 {
                    continue;
                } else {
                    ColChange { width: Some(Some((b + 2.0).clamp(4.0, 100.0).ceil())), hidden }
                };
                d.wb.set_columns(&s, col, col, &ch)?;
                widths.push(format!(
                    "{}={}",
                    xle_core::cellref::col_to_letters(col),
                    ch.width.flatten().unwrap_or_default()
                ));
            }
            done.push(if widths.is_empty() {
                format!("{}!{}: no values, widths unchanged", quote_sheet(&s), span(c1, c2))
            } else {
                format!("{}!{} autofit: {}", quote_sheet(&s), span(c1, c2), widths.join(" "))
            });
        } else {
            let ch = ColChange { width: width.map(|w| if w <= 0.0 { None } else { Some(w) }), hidden };
            d.wb.set_columns(&s, c1, c2, &ch)?;
            let mut what = vec![];
            if let Some(w) = width {
                what.push(if w <= 0.0 { "default width".to_string() } else { format!("width {w}") });
            }
            if let Some(h) = hidden {
                what.push(if h { "hidden".into() } else { "shown".into() });
            }
            done.push(format!("{}!{}: {}", quote_sheet(&s), span(c1, c2), what.join(", ")));
        }
    }
    let out = d.wb.save()?;
    Ok((out, json!({"layout": done, "cells_set": 0, "changes": [], "settings_changed": ["cols"]})))
}

/// Freeze panes at `cell` (rows above and columns left of it stay visible); `none` unfreezes.
pub fn freeze(bytes: &[u8], cell: &str, sheet: Option<&str>) -> R<(Vec<u8>, Value)> {
    let (sh, a1) = match crate::util::split_sheet(cell) {
        Some((s, a)) => (Some(s), a),
        None => (sheet.map(str::to_string), cell.trim().to_string()),
    };
    let mut wb = Workbook::open(bytes.to_vec())?;
    let s = sheet_name(&wb, sh.as_deref())?;
    let at = if a1.eq_ignore_ascii_case("none") || a1.eq_ignore_ascii_case("off") {
        None
    } else {
        Some(CellRef::parse(&a1.replace('$', "")).map_err(|_| {
            E(format!("{cell:?}: expected the first scrolling cell, e.g. B2 (freezes row 1 and column A), A2 (row 1 only), or none"))
        })?)
    };
    wb.freeze_panes(&s, at)?;
    let what = match at.filter(|c| c.row > 1 || c.col > 1) {
        None => format!("{}: panes unfrozen", quote_sheet(&s)),
        Some(c) => {
            let mut parts = vec![];
            if c.row > 1 {
                parts.push(if c.row == 2 { "row 1".to_string() } else { format!("rows 1-{}", c.row - 1) });
            }
            if c.col > 1 {
                parts.push(if c.col == 2 {
                    "column A".to_string()
                } else {
                    format!("columns A-{}", xle_core::cellref::col_to_letters(c.col - 1))
                });
            }
            format!("{}: froze {} (scrolling starts at {})", quote_sheet(&s), parts.join(" and "), c.to_a1())
        }
    };
    let out = wb.save()?;
    Ok((out, json!({"layout": [what], "cells_set": 0, "changes": [], "settings_changed": ["sheetViews"]})))
}

/// Merge (or unmerge) ranges. With `center`, merged cells are also centred
/// (Excel's Merge & Center). Merging cells that hold values besides the
/// top-left one is refused unless `discard` is set; then they are cleared, as Excel does.
pub fn merge(
    bytes: &[u8],
    targets: &[String],
    sheet: Option<&str>,
    unmerge: bool,
    center: bool,
    discard: bool,
) -> R<(Vec<u8>, Value)> {
    merge_opts(bytes, targets, sheet, unmerge, center, discard, false)
}

/// [`merge`]; with `fill` (unmerge only), every cell of an unmerged range takes the top-left
/// cell's value (for a formula, a reference to the top-left cell, so every cell shows its result).
pub fn merge_opts(
    bytes: &[u8],
    targets: &[String],
    sheet: Option<&str>,
    unmerge: bool,
    center: bool,
    discard: bool,
    fill: bool,
) -> R<(Vec<u8>, Value)> {
    if targets.is_empty() {
        return err("give the ranges, e.g. 'Report!A1:D1'");
    }
    let mut d = crate::Doc::open(bytes.to_vec())?;
    let mut done = vec![];
    let mut changes = vec![];
    let mut styler = crate::style::Styler::new();
    for t in targets {
        let res = crate::read::resolve(&mut d.wb, &d.meta, t, sheet).map_err(|e| E(format!("{t}: {e}")))?;
        let (s, r) = (res.sheet.clone(), res.range);
        if unmerge {
            let gone = d.wb.unmerge(&s, r)?;
            if gone.is_empty() {
                done.push(format!("{}!{}: nothing merged there", quote_sheet(&s), r.to_a1()));
            }
            for g in gone {
                if !fill {
                    done.push(format!(
                        "{}!{} unmerged (value stays in {})",
                        quote_sheet(&s),
                        g.to_a1(),
                        g.first.to_a1()
                    ));
                    continue;
                }
                let top = d.wb.get_cell(&s, &g.first.to_a1())?;
                let mut n = 0usize;
                for row in g.first.row..=g.last.row {
                    for col in g.first.col..=g.last.col {
                        let at = CellRef { row, col };
                        if at == g.first {
                            continue;
                        }
                        let before = d.wb.get_cell(&s, &at.to_a1())?;
                        match &top.formula {
                            // A formula: point at the top-left cell, so every cell shows the same result.
                            Some(_) => d.wb.set_formula(&s, &at.to_a1(), &g.first.to_a1())?,
                            None if top.value == CellValue::Empty => continue,
                            None => d.wb.set_value(&s, &at.to_a1(), top.value.clone())?,
                        }
                        n += 1;
                        let after = d.wb.get_cell(&s, &at.to_a1())?;
                        changes.push(json!({
                            "cell": format!("{}!{}", quote_sheet(&s), at.to_a1()),
                            "before": crate::util::cell_brief(&before, &d.meta),
                            "after": crate::util::cell_brief(&after, &d.meta),
                        }));
                    }
                }
                done.push(format!(
                    "{}!{} unmerged; {n} cell(s) filled with the value of {}",
                    quote_sheet(&s),
                    g.to_a1(),
                    g.first.to_a1()
                ));
            }
            continue;
        }
        if discard {
            let lost: Vec<(CellRef, xle_core::Cell)> =
                d.wb.cells_in(&s, r)?
                    .into_iter()
                    .filter(|(c, x)| *c != r.first && (x.formula.is_some() || x.value != CellValue::Empty))
                    .collect();
            for (c, x) in lost {
                changes.push(json!({
                    "cell": format!("{}!{}", quote_sheet(&s), c.to_a1()),
                    "before": crate::util::cell_brief(&x, &d.meta),
                    "after": null,
                }));
                d.wb.clear(&s, &c.to_a1())?;
            }
        }
        d.wb.merge(&s, r).map_err(|e| {
            let m = e.to_string();
            if m.contains("would discard") {
                E(format!("{m}, or pass --discard (MCP: discard=true) to clear them as Excel does"))
            } else {
                E(m)
            }
        })?;
        if center {
            let spec = crate::style::StyleSpec {
                change: xle_core::StyleChange {
                    h_align: Some("center".into()),
                    v_align: Some("center".into()),
                    ..Default::default()
                },
                ..Default::default()
            };
            styler.apply(&mut d.wb, &s, &[r.first], &spec)?;
        }
        done.push(format!("{}!{} merged{}", quote_sheet(&s), r.to_a1(), if center { " and centred" } else { "" }));
    }
    let out = d.wb.save()?;
    let mut rep =
        json!({"layout": done, "cells_set": changes.len(), "changes": changes, "settings_changed": ["mergeCells"]});
    if styler.count() > 0 {
        rep["cells_styled"] = json!(styler.count());
    }
    Ok((out, rep))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cols_spec() {
        assert_eq!(parse_cols("Sales!B:D", None).unwrap(), (Some("Sales".into()), 2, 4, None));
        assert_eq!(parse_cols("c", None).unwrap(), (None, 3, 3, None));
        assert_eq!(parse_cols("A2:C9", Some("S")).unwrap(), (Some("S".into()), 1, 3, Some((2, 9))));
        assert!(parse_cols("2:3", None).is_err());
    }
}
