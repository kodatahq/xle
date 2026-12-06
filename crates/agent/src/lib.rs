//! # xle-agent
//!
//! Agent-facing operations on top of the lossless `xle` core:
//!
//! - [`summary`]: token-efficient workbook overview (sheets, used ranges,
//!   header rows, tables, names, charts/pivots/comments counts, formulas).
//! - [`read`]: a range, sheet, table, table column or defined name as compact
//!   JSON (grid or records keyed by header) plus a markdown rendering, capped.
//! - [`apply`]: batch edits / template filling by cell, range, name or table column.
//! - [`diff`]: before vs after with proof that nothing else changed.
//! - [`cli::run`]: the `xle` command line, shared by the Rust binary and the
//!   Node and Python packages.
//!
//! All functions work on file bytes and return `serde_json::Value`s; the
//! bindings use [`call`], a single JSON-in/JSON-out entry point.

pub mod arrcalc;
pub mod audit;
pub mod calc;
pub mod charts;
pub mod check;
pub mod cli;
pub mod conventions;
pub mod csv;
pub mod diff;
pub mod edit;
pub mod features;
pub mod find;
pub mod images;
pub mod inspect;
pub mod layout;
pub mod legacy;
pub mod links;
pub mod meta;
pub mod names;
pub mod notes;
pub mod read;
pub mod rules;
pub mod sort;
pub mod style;
pub mod summary;
pub mod tables;
pub mod util;
pub mod visibility;

use serde_json::{json, Value};
pub use util::E;
use util::{err, R};
use xle_core::{CellRef, Range, Workbook};

/// An opened workbook plus the metadata the agent operations need.
pub struct Doc {
    pub wb: Workbook,
    pub meta: meta::Meta,
}

impl Doc {
    pub fn open(bytes: Vec<u8>) -> R<Doc> {
        if let Some(k @ ("xlsb" | "ods")) = legacy::kind(&bytes) {
            return err(format!(
                "this is a .{k} file; xle edits .xlsx/.xlsm: convert it with `xle import FILE.{k} -o FILE.xlsx` (MCP: xlsx_create with from), which reports what is not carried over"
            ));
        }
        let mut wb = Workbook::open(bytes)?;
        let meta = meta::Meta::load(&mut wb)?;
        Ok(Doc { wb, meta })
    }
}

pub fn summary(bytes: &[u8], file_name: Option<&str>) -> R<Value> {
    let mut d = Doc::open(bytes.to_vec())?;
    summary::summary(&mut d.wb, &d.meta, file_name)
}

pub fn read(bytes: &[u8], args: &read::ReadArgs) -> R<Value> {
    let mut d = Doc::open(bytes.to_vec())?;
    read::read(&mut d.wb, &d.meta, args)
}

/// Apply edits and return the new file bytes plus a change report.
pub fn apply(bytes: &[u8], edits: &[edit::EditSpec], recalc_on_open: bool) -> R<(Vec<u8>, Value)> {
    apply_with(bytes, edits, recalc_on_open, true)
}

/// [`apply`], choosing whether values written next to a table grow it (see [`edit::apply_with`]).
pub fn apply_with(
    bytes: &[u8],
    edits: &[edit::EditSpec],
    recalc_on_open: bool,
    extend_tables: bool,
) -> R<(Vec<u8>, Value)> {
    let mut d = Doc::open(bytes.to_vec())?;
    d.wb.options.recalc_on_open = recalc_on_open;
    let mut report = edit::apply_with(&mut d.wb, &d.meta, edits, extend_tables)?;
    let out = d.wb.save()?;
    add_notes(&mut report, d.wb.take_notes());
    Ok((out, report))
}

/// Fill down / right (see [`edit::fill_specs`]) and return the new bytes plus a change report.
pub fn fill(
    bytes: &[u8],
    target: &str,
    sheet: Option<&str>,
    formula: Option<&str>,
    right: bool,
    recalc_on_open: bool,
    extend_tables: bool,
) -> R<(Vec<u8>, Value)> {
    let mut d = Doc::open(bytes.to_vec())?;
    d.wb.options.recalc_on_open = recalc_on_open;
    let (specs, same) = edit::fill_specs(&mut d.wb, &d.meta, target, sheet, formula, right)?;
    let mut report = if specs.is_empty() {
        json!({"cells_set": 0, "changes": []})
    } else {
        edit::apply_with(&mut d.wb, &d.meta, &specs, extend_tables)?
    };
    if same > 0 {
        report["cells_unchanged"] = json!(same);
        add_notes(
            &mut report,
            vec![format!("{same} cell(s) already held what the fill writes there and were left as they are")],
        );
    }
    // Like Ctrl+D: unformatted target cells take the source cell's format
    // (cells that already have a format keep it).
    if formula.is_none() {
        let res = read::resolve(&mut d.wb, &d.meta, target, sheet)?;
        let mut r = res.range;
        if res.kind == "table" {
            r.first.row = res.data_first_row.unwrap_or(r.first.row);
            r.last.row = res.data_last_row.unwrap_or(r.last.row);
        }
        let mut n = 0usize;
        let (outer, inner) = if right {
            (r.first.row..=r.last.row, r.first.col + 1..=r.last.col)
        } else {
            (r.first.col..=r.last.col, r.first.row + 1..=r.last.row)
        };
        for o in outer {
            let src = if right { CellRef { row: o, col: r.first.col } } else { CellRef { row: r.first.row, col: o } };
            let Some(sx) = d.wb.effective_style(&res.sheet, &src.to_a1())?.filter(|x| *x != 0) else { continue };
            for i in inner.clone() {
                let at = if right { CellRef { row: o, col: i } } else { CellRef { row: i, col: o } };
                if d.wb.effective_style(&res.sheet, &at.to_a1())?.unwrap_or(0) == 0 {
                    d.wb.set_style(&res.sheet, &at.to_a1(), sx)?;
                    n += 1;
                }
            }
        }
        if n > 0 {
            report["cells_styled"] = json!(n);
            add_notes(
                &mut report,
                vec![format!("{n} unformatted cell(s) took the format of the source cell, as Ctrl+D does")],
            );
        }
    }
    let out = d.wb.save()?;
    add_notes(&mut report, d.wb.take_notes());
    Ok((out, report))
}

/// Where to put a new sheet: `before` / `after` an existing sheet, else at the end.
fn sheet_position(wb: &Workbook, before: Option<&str>, after: Option<&str>) -> R<Option<usize>> {
    let find = |n: &str| {
        wb.sheet_names()
            .iter()
            .position(|s| s.eq_ignore_ascii_case(n))
            .ok_or_else(|| E(format!("no sheet named {n:?}; sheets: {}", wb.sheet_names().join(", "))))
    };
    Ok(match (before, after) {
        (Some(b), _) => Some(find(b)?),
        (None, Some(a)) => Some(find(a)? + 1),
        _ => None,
    })
}

/// Add an empty sheet (optionally copying `source`), then apply `edits`
/// (bare A1 targets go to the new sheet).
pub fn add_sheet(
    bytes: &[u8],
    name: &str,
    source: Option<&str>,
    before: Option<&str>,
    after: Option<&str>,
    edits: &[edit::EditSpec],
    recalc_on_open: bool,
) -> R<(Vec<u8>, Value)> {
    let mut wb = Workbook::open(bytes.to_vec())?;
    wb.options.recalc_on_open = recalc_on_open;
    let pos = sheet_position(&wb, before, after)?;
    match source {
        Some(src) => wb.copy_sheet(src, name, pos)?,
        None => wb.add_sheet(name, pos)?,
    };
    let actual = wb.sheet_names().into_iter().find(|s| s == name).unwrap_or_else(|| name.to_string());
    let mut report = json!({"sheet_added": actual, "cells_set": 0, "changes": []});
    if !edits.is_empty() {
        let meta = meta::Meta::load(&mut wb)?;
        let edits: Vec<edit::EditSpec> = edits
            .iter()
            .map(|e| edit::EditSpec { sheet: e.sheet.clone().or_else(|| Some(actual.clone())), ..e.clone() })
            .collect();
        let r = edit::apply(&mut wb, &meta, &edits)?;
        report["cells_set"] = r["cells_set"].clone();
        report["changes"] = r["changes"].clone();
        for k in ["cells_styled", "styles"] {
            if let Some(x) = r.get(k) {
                report[k] = x.clone();
            }
        }
        if let Some(o) = r.get("changes_omitted") {
            report["changes_omitted"] = o.clone();
        }
    }
    let out = wb.save()?;
    add_notes(&mut report, wb.take_notes());
    Ok((out, report))
}

/// Rename a sheet; every reference to it follows (see `Workbook::rename_sheet`).
pub fn rename_sheet(bytes: &[u8], old: &str, new: &str, recalc_on_open: bool) -> R<(Vec<u8>, Value)> {
    let mut wb = Workbook::open(bytes.to_vec())?;
    wb.options.recalc_on_open = recalc_on_open;
    let r = wb.rename_sheet(old, new)?;
    let out = wb.save()?;
    let mut report = json!({
        "sheet_renamed": {"from": r.old, "to": r.new},
        "references_updated": r.references_updated,
        "parts_changed": r.parts_changed.len(),
        "cells_set": 0,
        "changes": [],
    });
    if !r.text_mentions.is_empty() {
        report["text_mentions"] = json!(r.text_mentions);
    }
    add_notes(&mut report, wb.take_notes());
    Ok((out, report))
}

/// Delete a sheet. References to it refuse the delete unless `force`, which
/// turns references in formulas and names into `#REF!` as Excel does.
pub fn delete_sheet(bytes: &[u8], name: &str, force: bool, recalc_on_open: bool) -> R<(Vec<u8>, Value)> {
    let mut wb = Workbook::open(bytes.to_vec())?;
    wb.options.recalc_on_open = recalc_on_open;
    let r = wb.delete_sheet(name, force)?;
    let out = wb.save()?;
    let mut report = json!({
        "sheet_deleted": r.sheet,
        "parts_removed": r.parts_removed,
        "cells_set": 0,
        "changes": [],
    });
    if !r.ref_errors.is_empty() {
        report["ref_errors"] = json!(r.ref_errors);
    }
    if !r.names_removed.is_empty() {
        report["names_removed"] = json!(r.names_removed);
    }
    if !r.text_mentions.is_empty() {
        report["text_mentions"] = json!(r.text_mentions);
    }
    add_notes(&mut report, wb.take_notes());
    Ok((out, report))
}

/// Apply edits (if any) without writing, evaluate, and report the values of
/// `targets` (or of every formula whose value changes). Nothing is saved.
pub fn calc(bytes: &[u8], edits: &[edit::EditSpec], targets: &[String], sheet: Option<&str>, max: usize) -> R<Value> {
    calc_from(bytes, bytes, edits, targets, sheet, max)
}

/// [`calc`] on `bytes` (e.g. a workbook with staged edits) with `base` (the file
/// as opened) as the trust baseline, so cells downstream of the staged edits are
/// computed instead of refused for disagreeing with their now-stale cached values.
pub fn calc_from(
    base: &[u8],
    bytes: &[u8],
    edits: &[edit::EditSpec],
    targets: &[String],
    sheet: Option<&str>,
    max: usize,
) -> R<Value> {
    let after = if edits.is_empty() { bytes.to_vec() } else { apply(bytes, edits, true)?.0 };
    let mut v = calc::report(base, &after, targets, sheet, max)?;
    v["what_if"] = json!(!edits.is_empty());
    Ok(v)
}

/// Write computed results as cached values (formulas untouched). `before` is
/// the file as opened (the trust baseline), `after` the file to update.
pub fn recalc(before: &[u8], after: &[u8], recalc_on_open: bool) -> R<(Vec<u8>, Value)> {
    calc::write_cached(before, after, recalc_on_open)
}

/// Parse `Sheet!8`, `8`, `8:10`, `Sheet!C`, `C:E` into (sheet, rows?, at, count).
fn parse_where(spec: &str, sheet: Option<&str>) -> R<(Option<String>, bool, u32, Option<u32>)> {
    let (sh, area) = match util::split_sheet(spec) {
        Some((s, a)) => (Some(s), a),
        None => (sheet.map(str::to_string), spec.trim().to_string()),
    };
    let area = area.replace('$', "");
    let (a, b) = area.split_once(':').unwrap_or((&area, &area));
    let num = |x: &str| x.parse::<u32>().ok().filter(|n| *n > 0);
    let col = |x: &str| {
        (!x.is_empty() && x.len() <= 3 && x.chars().all(|c| c.is_ascii_alphabetic()))
            .then(|| xle_core::cellref::col_of(x.to_ascii_uppercase().as_bytes()))
            .flatten()
    };
    if let (Some(x), Some(y)) = (num(a), num(b)) {
        return Ok((sh, true, x.min(y), (a != b).then(|| x.max(y) - x.min(y) + 1)));
    }
    if let (Some(x), Some(y)) = (col(a), col(b)) {
        return Ok((sh, false, x.min(y), (a != b).then(|| x.max(y) - x.min(y) + 1)));
    }
    err(format!("{spec:?}: expected a row number (Sales!8, 8:10) or a column letter (Sales!C, C:E)"))
}

/// Insert or delete rows/columns, then apply `edits`. The report proves the
/// change: for an insert, deleting the new rows again must give back the
/// original file; for a delete, re-inserting lists exactly what was lost.
#[allow(clippy::too_many_arguments)]
pub fn shift(
    bytes: &[u8],
    spec: &str,
    sheet: Option<&str>,
    count: Option<u32>,
    insert: bool,
    want_rows: Option<bool>,
    edits: &[edit::EditSpec],
    recalc_on_open: bool,
) -> R<(Vec<u8>, Value)> {
    shift_with(bytes, spec, sheet, count, insert, want_rows, edits, recalc_on_open, None)
}

/// [`shift`] with the formatting of inserted rows/columns: `above`/`left`
/// (Excel's default, also used when `None`), `below`/`right`, or `none`.
#[allow(clippy::too_many_arguments)]
pub fn shift_with(
    bytes: &[u8],
    spec: &str,
    sheet: Option<&str>,
    count: Option<u32>,
    insert: bool,
    want_rows: Option<bool>,
    edits: &[edit::EditSpec],
    recalc_on_open: bool,
    format_from: Option<&str>,
) -> R<(Vec<u8>, Value)> {
    let (sh, rows, at, range_count) = parse_where(spec, sheet)?;
    if let Some(w) = want_rows {
        if w != rows {
            return err(format!(
                "{spec:?} names {} but this command works on {}",
                if rows { "rows" } else { "columns" },
                if w { "rows" } else { "columns" }
            ));
        }
    }
    let n = count.or(range_count).unwrap_or(1);
    if n == 0 || n > 100_000 {
        return err("count must be between 1 and 100000");
    }
    let mut wb = Workbook::open(bytes.to_vec())?;
    wb.options.recalc_on_open = recalc_on_open;
    let sheet_name = match sh {
        Some(s) => s,
        None => read::default_sheet(&wb)?,
    };
    let sheet_name = wb
        .sheet_names()
        .into_iter()
        .find(|x| x.eq_ignore_ascii_case(&sheet_name))
        .ok_or_else(|| E(format!("no sheet named {sheet_name:?}")))?;
    let run = |w: &mut Workbook, ins: bool| -> R<xle_core::shift::ShiftReport> {
        Ok(match (rows, ins) {
            (true, true) => w.insert_rows(&sheet_name, at, n)?,
            (true, false) => w.delete_rows(&sheet_name, at, n)?,
            (false, true) => w.insert_cols(&sheet_name, at, n)?,
            (false, false) => w.delete_cols(&sheet_name, at, n)?,
        })
    };
    let r = run(&mut wb, insert)?;
    let shifted = wb.save()?;
    let notes = wb.take_notes();
    // Inverse check.
    let mut inv = Workbook::open(shifted.clone())?;
    inv.options.recalc_on_open = recalc_on_open;
    run(&mut inv, !insert)?;
    let back = inv.save()?;
    let d = diff(bytes, &back, 50)?;
    let label = |v: u32| if rows { v.to_string() } else { xle_core::cellref::col_to_letters(v) };
    let what = if rows { "row" } else { "column" };
    let check = if insert {
        if d["lossless"] == json!(true) && d["cells_changed"] == json!(0) {
            format!(
                "undo check passed: deleting the {n} new {what}(s) gives back the original (nothing else changed; {})",
                d["verdict"].as_str().unwrap_or("")
            )
        } else {
            format!(
                "ATTENTION: undo check failed: deleting the new {what}(s) does not give back the original: {}",
                d["verdict"].as_str().unwrap_or("")
            )
        }
    } else {
        // A delete removes, on the target sheet, cells and also row/column
        // formats, merges, comments and anchors inside the deleted span.
        // Anything else that differs after re-inserting is unexpected.
        let other_sheet =
            d["sheets"].as_array().into_iter().flatten().any(|x| {
                x["rest_of_sheet_identical"] == json!(false) && x["sheet"].as_str() != Some(sheet_name.as_str())
            });
        let added_removed = d["parts"]["added"].as_array().is_some_and(|a| !a.is_empty())
            || d["parts"]["removed"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|p| !p.as_str().unwrap_or("").to_lowercase().ends_with("calcchain.xml"));
        if other_sheet || added_removed {
            format!(
                "ATTENTION: re-inserting the {what}(s) shows changes beyond the deleted cells: {}",
                d["verdict"].as_str().unwrap_or("")
            )
        } else {
            format!(
                "{} cell(s) lost with the deleted {what}(s) or now #REF! (listed under removed); formats, merges, comments and drawing anchors inside the deleted {what}(s) go with them; no other sheet changed",
                d["cells_changed"]
            )
        }
    };
    let mut report = json!({
        "structure": format!("{} {n} {what}(s) at {}!{}", if insert { "inserted" } else { "deleted" }, util::quote_sheet(&sheet_name), label(at)),
        "parts_changed": r.parts_changed.len(),
        "cells_set": 0,
        "changes": [],
        "lossless": d["lossless"].clone(),
        "check": check,
    });
    if !insert {
        report["removed"] = d["cells"].clone();
        report["lossless"] = json!(!check.starts_with("ATTENTION"));
    } else if d["lossless"] != json!(true) || d["cells_changed"] != json!(0) {
        report["lossless"] = json!(false);
    }
    add_notes(&mut report, notes);
    let mut out = shifted;
    // Formatting of the new rows/columns, as Excel's "Format Same As Above".
    if insert {
        // Excel's default is the row above; right under a table's header row that
        // would copy the header's look onto data rows, so take the row below instead.
        let under_header = rows && format_from.is_none() && {
            let mut w0 = Workbook::open(bytes.to_vec())?;
            let names = w0.sheet_names();
            w0.tables()?.iter().any(|t| {
                names.get(t.sheet).is_some_and(|n| *n == sheet_name) && t.header_row() == Some(at.saturating_sub(1))
            })
        };
        let from = format_from.unwrap_or(if !rows {
            "left"
        } else if under_header {
            "below"
        } else {
            "above"
        });
        let before_side = matches!(from, "above" | "left");
        let src = if from == "none" {
            None
        } else if before_side && at > 1 {
            Some(at - 1)
        } else if !before_side || at == 1 {
            Some(at + n)
        } else {
            None
        };
        let max = if rows { xle_core::cellref::MAX_ROW } else { xle_core::cellref::MAX_COL };
        if let Some(src) = src.filter(|s| *s <= max) {
            let mut w = Workbook::open(out.clone())?;
            w.options.recalc_on_open = recalc_on_open;
            let line = if rows {
                Range {
                    first: CellRef { row: src, col: 1 },
                    last: CellRef { row: src, col: xle_core::cellref::MAX_COL },
                }
            } else {
                Range {
                    first: CellRef { row: 1, col: src },
                    last: CellRef { row: xle_core::cellref::MAX_ROW, col: src },
                }
            };
            let styled: Vec<(CellRef, u32)> =
                w.styles_in(&sheet_name, line)?.into_iter().filter(|(_, x)| *x != 0).collect();
            if !styled.is_empty() {
                for (c, xf) in &styled {
                    for k in 0..n {
                        let at2 = if rows {
                            CellRef { row: at + k, col: c.col }
                        } else {
                            CellRef { row: c.row, col: at + k }
                        };
                        w.set_style(&sheet_name, &at2.to_a1(), *xf)?;
                    }
                }
                out = w.save()?;
                let what_src = if rows { src.to_string() } else { xle_core::cellref::col_to_letters(src) };
                add_notes(
                    &mut report,
                    vec![format!(
                        "new {what}(s) formatted like {what} {what_src} ({} cell style(s) copied; format_from=none, CLI --format-from none, leaves them unformatted)",
                        styled.len() * n as usize
                    )],
                );
            }
        }
    }
    if !edits.is_empty() {
        let mut w = Workbook::open(out.clone())?;
        w.options.recalc_on_open = recalc_on_open;
        let meta = meta::Meta::load(&mut w)?;
        let edits: Vec<edit::EditSpec> = edits
            .iter()
            .map(|e| edit::EditSpec { sheet: e.sheet.clone().or_else(|| Some(sheet_name.clone())), ..e.clone() })
            .collect();
        let er = edit::apply(&mut w, &meta, &edits)?;
        out = w.save()?;
        add_notes(&mut report, w.take_notes());
        report["cells_set"] = er["cells_set"].clone();
        report["changes"] = er["changes"].clone();
        for k in ["cells_styled", "styles"] {
            if let Some(x) = er.get(k) {
                report[k] = x.clone();
            }
        }
    }
    if insert && rows {
        let notes = table_formula_gaps(&out, &sheet_name, at, n)?;
        add_notes(&mut report, notes);
    }
    Ok((out, report))
}

/// Rows `at..at+n` just inserted into a table: its formula columns that the rows
/// around them fill but the new rows leave empty (Excel fills a calculated
/// column; here the agent has to), as notes saying how to fill them.
fn table_formula_gaps(bytes: &[u8], sheet: &str, at: u32, n: u32) -> R<Vec<String>> {
    let mut w = Workbook::open(bytes.to_vec())?;
    let names = w.sheet_names();
    let mut notes = vec![];
    for t in w.tables()? {
        if names.get(t.sheet).map(String::as_str) != Some(sheet) {
            continue;
        }
        let first_data = t.range.first.row + t.header_rows;
        let last_data = t.range.last.row.saturating_sub(t.totals_rows);
        if at < first_data || at + n - 1 > last_data {
            continue;
        }
        let mut gaps = vec![];
        for (i, name) in t.columns.iter().enumerate() {
            let col = t.range.first.col + i as u32;
            let is_formula = |w: &mut Workbook, row: u32| -> bool {
                (first_data..=last_data).contains(&row)
                    && w.get_cell(sheet, &CellRef { row, col }.to_a1()).is_ok_and(|c| c.formula.is_some())
            };
            let around = (at > first_data && is_formula(&mut w, at - 1)) || is_formula(&mut w, at + n);
            let empty = (at..at + n).all(|r| {
                w.get_cell(sheet, &CellRef { row: r, col }.to_a1())
                    .is_ok_and(|c| c.formula.is_none() && c.value == xle_core::CellValue::Empty)
            });
            if around && empty {
                gaps.push(name.clone());
            }
        }
        if !gaps.is_empty() {
            let rows_s = if n == 1 { format!("row {at}") } else { format!("rows {at}-{}", at + n - 1) };
            let cols: Vec<String> = gaps.iter().map(|g| format!("{}[{g}]", t.name)).collect();
            notes.push(format!(
                "the new {rows_s} of table {} {} no formula in {} while the rows around do; copy it down with xlsx_fill_down (target {}; CLI: fill-down), or the totals and charts that read the column miss the new rows",
                t.name,
                if gaps.len() == 1 { "has" } else { "have" },
                gaps.join(", "),
                cols.join(", ")
            ));
        }
    }
    Ok(notes)
}

/// Attach the engine's consistency notes (renames propagated, pivots flagged…) to a report.
pub fn add_notes(report: &mut Value, notes: Vec<String>) {
    if !notes.is_empty() {
        let mut all: Vec<Value> = report["notes"].as_array().cloned().unwrap_or_default();
        all.extend(notes.into_iter().map(Value::String));
        report["notes"] = Value::Array(all);
    }
}

pub fn diff(before: &[u8], after: &[u8], max_cells: usize) -> R<Value> {
    diff::diff(before, after, max_cells)
}

/// Text rendering of an edit report.
pub fn report_text(r: &Value) -> String {
    let mut s = names::report_text(r);
    s.push_str(&notes::report_text(r));
    s.push_str(&tables::report_text(r));
    s.push_str(&links::report_text(r));
    if let Some(n) = r["structure"].as_str() {
        s.push_str(&format!("{n}\n"));
    }
    if let Some(o) = r["sheet_renamed"].as_object() {
        s.push_str(&format!(
            "renamed sheet {} to {}\n",
            util::quote_sheet(o["from"].as_str().unwrap_or("")),
            util::quote_sheet(o["to"].as_str().unwrap_or(""))
        ));
    }
    if let Some(c) = r["created"].as_array() {
        let names: Vec<String> = c.iter().filter_map(|x| x.as_str()).map(util::quote_sheet).collect();
        s.push_str(&format!("new workbook with sheet(s) {}\n", names.join(", ")));
    }
    for l in r["layout"].as_array().into_iter().flatten() {
        s.push_str(&format!("{}\n", l.as_str().unwrap_or("")));
    }
    if let Some(n) = r["sheet_deleted"].as_str() {
        s.push_str(&format!("deleted sheet {}\n", util::quote_sheet(n)));
        let refs: Vec<&str> = r["ref_errors"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
        if !refs.is_empty() {
            s.push_str(&format!("  now #REF! (referred to the deleted sheet): {}\n", refs.join(", ")));
        }
        let names: Vec<&str> = r["names_removed"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
        if !names.is_empty() {
            s.push_str(&format!("  sheet-scoped names removed with it: {}\n", names.join(", ")));
        }
        let tm: Vec<&str> = r["text_mentions"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
        if !tm.is_empty() {
            s.push_str(&format!(
                "  these formulas name the sheet inside text (INDIRECT…) and will now fail: {}\n",
                tm.join(", ")
            ));
        }
    }
    if let Some(n) = r["sheet_added"].as_str() {
        s.push_str(&format!("added sheet {}\n", util::quote_sheet(n)));
    }
    if r["imported"].get("format").is_some() {
        s.push_str(&legacy::import_text(r));
    } else if r.get("imported").is_some() {
        s.push_str(&csv::import_text(r));
    }
    let quiet = r["cells_set"] == json!(0)
        && (r.get("layout").is_some()
            || r.get("imported").is_some()
            || r.get("sheet_deleted").is_some()
            || r.get("sheet_renamed").is_some()
            || r.get("name_defined").is_some()
            || r.get("name_changed").is_some()
            || r.get("name_removed").is_some()
            || r.get("cell_notes").is_some()
            || r.get("table_created").is_some()
            || (r.get("links").is_some() && r["cells_set"] == json!(0)));
    if !quiet {
        s.push_str(&format!("set {} cell(s)\n", r["cells_set"]));
    }
    for c in r["changes"].as_array().into_iter().flatten() {
        let via = c["via"].as_str().map(|v| format!(" (via {v})")).unwrap_or_default();
        s.push_str(&format!(
            "  {}{}: {} → {}\n",
            c["cell"].as_str().unwrap_or(""),
            via,
            util::brief_text15(&c["before"]),
            util::brief_text15(&c["after"])
        ));
    }
    if let Some(n) = r["changes_omitted"].as_u64() {
        s.push_str(&format!("  …{n} more\n"));
    }
    s.push_str(&tables::extended_text(r));
    if let Some(n) = r["cells_styled"].as_u64() {
        s.push_str(&format!("formatted {n} cell(s)\n"));
        for (k, v) in r["styles"].as_object().into_iter().flatten() {
            s.push_str(&format!("  {k}: {}\n", v.as_str().unwrap_or("")));
        }
    }
    for n in r["notes"].as_array().into_iter().flatten() {
        s.push_str(&format!("note: {}\n", n.as_str().unwrap_or("")));
    }
    for c in r["removed"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "  removed {}: {} → {}\n",
            c["cell"].as_str().unwrap_or(""),
            util::brief_text(&c["before"]),
            util::brief_text(&c["after"])
        ));
    }
    if let Some(c) = r["check"].as_str().filter(|_| r.get("structure").is_some()) {
        s.push_str(&format!("check: {c}\n"));
    }
    if r.get("calc").is_some() {
        s.push_str(&recalc_text(&r["calc"]));
    }
    s
}

/// Text rendering of a recalc report.
pub fn recalc_text(v: &Value) -> String {
    let mut s = format!(
        "recalc: {} cached value(s) written, {} already current; formula cells: {}\n",
        v["cached_values_written"],
        v["already_current"],
        calc::counts_text(&v["formulas"])
    );
    for r in v["refused"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "  not computed {}: {}\n",
            r["cell"].as_str().unwrap_or(""),
            r["reason"].as_str().unwrap_or("")
        ));
    }
    if let Some(n) = v["refused_count"].as_u64().filter(|n| *n > 50) {
        s.push_str(&format!("  …{} more not computed\n", n - 50));
    }
    s
}

pub struct CallResult {
    pub json: Value,
    pub text: String,
    /// New file bytes for `set` / `fill`.
    pub bytes: Option<Vec<u8>>,
}

/// Single entry point for the bindings.
///
/// | op | inputs | args |
/// |---|---|---|
/// | `summary` | file | `{file_name?}` |
/// | `read` | file | `{target?, sheet?, formulas?, formats?, records?, max_cells?, offset?}` |
/// | `set` | file | `{edits: [{sheet?, cell, value?, formula?}], sheet?, recalc?}` |
/// | `fill` | file | `{values: {name_or_cell: value}, sheet?, recalc?}` |
/// | `fill_down` / `fill_right` | file | `{target, formula?, sheet?, recalc?}` |
/// | `add_sheet` | file | `{name, before?, after?, edits?, recalc?}` |
/// | `copy_sheet` | file | `{source, name, before?, after?, recalc?}` |
/// | `calc` | file [, original] | `{targets?, edits?, sheet?, max_cells?}` (what-if, nothing written) |
/// | `recalc` | file [, original] | `{recalc?}` (writes trusted results as cached values) |
/// | `insert_rows` / `delete_rows` / `insert_cols` / `delete_cols` | file | `{at, count?, sheet?, edits?, recalc?}` |
/// | `style` | file | `{targets, style: {like?, number_format?, bold?, italic?, fill?, color?}, sheet?}` |
/// | `define_name` | file | `{name, refers_to? (range, constant or formula), scope? (sheet), sheet?, remove?, force?}` |
/// | `note` | file | `{cell, text?, author?, remove?, sheet?}` or `{notes: [{cell, text}], author?}` (cell notes) |
/// | `table` | file | `{target (range, or one cell of the block), name?, style?, totals?, sheet?}` (Insert > Table) |
/// | `rows` | file | `{targets ("Sales!3:5", 7), hidden?, height? (points; negative resets), sheet?}` |
/// | `sheet_visibility` | file | `{sheet, state: visible\|hidden\|veryHidden}` |
/// | `link` | file | `{cell, target (https://…, mailto:…, 'Sheet'!A1 or a name), text?, tooltip?, style? (default true), remove?, sheet?}` or `{links: [...]}` |
/// | `image` | file, picture | `{at (cell), width?, height? (px; one keeps proportions), name?, alt?, sheet?}` (PNG, JPEG, GIF) |
/// | `rename_sheet` | file | `{sheet, name}` |
/// | `delete_sheet` | file | `{sheet, force?}` (force: references become #REF!) |
/// | `import` | .xls/.xlsb/.ods, or csv [, workbook] | as import_csv; legacy formats become a new workbook |
/// | `import_csv` | csv [, workbook] | `{sheet?, delimiter?, encoding?, decimal_comma?, text?, header?}` (new workbook, or a new sheet in the workbook) |
/// | `export_csv` | file | `{target?, sheet?, delimiter?, bom?}` (bytes = CSV) |
/// | `validate` | file | `{targets, list? \| whole? \| decimal? \| date? \| text_length? \| custom?, prompt?, error?, style?, allow_blank?, replace?, remove?}` |
/// | `cond_format` | file | `{targets, when? \| formula? \| contains? \| duplicates? \| unique? \| top? \| bottom? \| above_average? \| below_average? \| color_scale? \| data_bar?, percent?, fill?, color?, bold?, italic?, remove?}` |
/// | `chart` | file | `{type: column\|bar\|line\|pie\|scatter, data, title?, at?, size?: "8x15", legend?}` |
/// | `create` | (none) | `{sheets?: [names], edits?}` (a new workbook) |
/// | `columns` | file | `{targets, width? (number or "default"), autofit?, hidden?, sheet?}` |
/// | `freeze` | file | `{cell: "B2" or "none", sheet?}` |
/// | `merge` / `unmerge` | file | `{targets, center?, discard?, sheet?}` |
/// | `features` | file | `{sheet?, only?: [comments, merged, cond_formats, validations, links, tables, charts, images, pivots, sheet, names]}` |
/// | `xml` | file | `{part? or target?, sheet?, offset?, max_chars?}` (raw XML, read-only) |
/// | `errors` | file | `{max_cells?}` |
/// | `find` | file | `{terms: [..], sheet?, max_cells?}` (rows containing every term) |
/// | `audit_written` | before, after | `{}` (audit findings on the cells a write changed, new ones only) |
/// | `audit` | file [, earlier file] | `{target?, sheet?, max_cells?}` (model checks; with an earlier file, only new findings) |
/// | `trace` | file | `{target, direction?: precedents|dependents, depth?, sheet?}` |
/// | `goal_seek` | file | `{set_cell, to, changing, sheet?}` (nothing written) |
/// | `diff` | before, after | `{max_cells?, allow?: [worksheet elements changed on purpose, e.g. "cols"]}` |
pub fn call(op: &str, inputs: &[&[u8]], args: &Value) -> R<CallResult> {
    let first = || inputs.first().copied().ok_or_else(|| E("missing input file".into()));
    let sheet = args["sheet"].as_str();
    let recalc = args["recalc"].as_bool().unwrap_or(true);
    Ok(match op {
        "summary" => {
            let v = summary(first()?, args["file_name"].as_str())?;
            CallResult { text: summary::summary_text(&v), json: v, bytes: None }
        }
        "read" => {
            let v = read(first()?, &read::ReadArgs::from_json(args))?;
            CallResult { text: read::read_markdown(&v), json: v, bytes: None }
        }
        "set" | "fill" => {
            let edits = if op == "set" {
                edit::parse_edits(&args["edits"], sheet)?
            } else {
                edit::fill_edits(&args["values"], sheet)?
            };
            if edits.is_empty() {
                return Err(E("no edits given".into()));
            }
            let extend = args["extend_tables"].as_bool().unwrap_or(true);
            let (mut bytes, mut rep) = apply_with(first()?, &edits, recalc, extend)?;
            if args["calc"].as_bool() == Some(true) {
                let (b2, c) = self::recalc(first()?, &bytes, recalc)?;
                bytes = b2;
                rep["calc"] = c;
            }
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "calc" => {
            let edits = if args["edits"].is_null() { vec![] } else { edit::parse_edits(&args["edits"], sheet)? };
            let targets: Vec<String> = match &args["targets"] {
                Value::String(s) => vec![s.clone()],
                Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                _ => vec![],
            };
            let base = inputs.get(1).copied().unwrap_or(first()?);
            let max = args["max_cells"].as_u64().unwrap_or(200) as usize;
            let v = calc_from(base, first()?, &edits, &targets, sheet, max)?;
            CallResult { text: calc::report_text(&v), json: v, bytes: None }
        }
        "recalc" => {
            let base = inputs.get(1).copied().unwrap_or(first()?);
            let (bytes, v) = self::recalc(base, first()?, recalc)?;
            CallResult { text: recalc_text(&v), json: v, bytes: Some(bytes) }
        }
        "fill_down" | "fill_right" => {
            let target = args["target"]
                .as_str()
                .or(args["range"].as_str())
                .ok_or_else(|| E("fill needs a target range".into()))?;
            let extend = args["extend_tables"].as_bool().unwrap_or(true);
            let (bytes, rep) =
                fill(first()?, target, sheet, args["formula"].as_str(), op == "fill_right", recalc, extend)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "add_sheet" | "copy_sheet" => {
            let name = args["name"].as_str().ok_or_else(|| E(format!("{op} needs a sheet name")))?;
            let source = if op == "copy_sheet" {
                Some(args["source"].as_str().ok_or_else(|| E("copy_sheet needs a source sheet".into()))?)
            } else {
                None
            };
            let edits = if args["edits"].is_null() { vec![] } else { edit::parse_edits(&args["edits"], None)? };
            let (bytes, rep) =
                add_sheet(first()?, name, source, args["before"].as_str(), args["after"].as_str(), &edits, recalc)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "insert_rows" | "delete_rows" | "insert_cols" | "delete_cols" => {
            let at = match &args["at"] {
                Value::Number(n) => n.to_string(),
                Value::String(s) => s.clone(),
                _ => return Err(E(format!("{op} needs `at` (row number, column letter, or Sheet!8)"))),
            };
            let edits = if args["edits"].is_null() { vec![] } else { edit::parse_edits(&args["edits"], None)? };
            let (bytes, rep) = shift_with(
                first()?,
                &at,
                sheet,
                args["count"].as_u64().map(|n| n as u32),
                op.starts_with("insert"),
                Some(op.ends_with("rows")),
                &edits,
                recalc,
                args["format_from"].as_str(),
            )?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "style" => {
            let targets: Vec<String> = match (&args["targets"], &args["target"]) {
                (Value::Array(a), _) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                (Value::String(s), _) | (_, Value::String(s)) => vec![s.clone()],
                _ => vec![],
            };
            let spec = style::StyleSpec::from_json(&args["style"])?;
            let (bytes, rep) = style::style(first()?, &targets, sheet, &spec, recalc)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "delete_sheet" => {
            let name = args["sheet"]
                .as_str()
                .or(args["name"].as_str())
                .ok_or_else(|| E("delete_sheet needs `sheet`".into()))?;
            let (bytes, rep) = delete_sheet(first()?, name, args["force"].as_bool().unwrap_or(false), recalc)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "import" if legacy::kind(first()?).is_some() => {
            if inputs.len() > 1 {
                return Err(E("a .xls/.xlsb/.ods file becomes a new workbook; it cannot be added into another".into()));
            }
            let (_, bytes, rep) = legacy::import(first()?)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "import_csv" | "import" => {
            let o = csv::ImportOptions {
                delimiter: args["delimiter"].as_str().map(csv::delimiter_arg).transpose()?.flatten(),
                encoding: args["encoding"].as_str().map(str::to_string),
                decimal_comma: args["decimal_comma"].as_bool(),
                no_types: args["text"].as_bool().unwrap_or(false),
                header: args["header"].as_bool().unwrap_or(false),
            };
            let (_, bytes, rep) = csv::import(first()?, inputs.get(1).copied(), sheet, &o)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "export_csv" => {
            let d = args["delimiter"].as_str().map(csv::delimiter_arg).transpose()?.flatten().unwrap_or(',');
            let (bytes, rep) =
                csv::export(first()?, args["target"].as_str(), sheet, d, args["bom"].as_bool().unwrap_or(false))?;
            CallResult { text: csv::export_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "validate" => {
            let targets = str_list(&args["targets"]).into_iter().chain(str_list(&args["target"])).collect::<Vec<_>>();
            let (bytes, rep) = rules::validate(first()?, &targets, sheet, &rules::ValidateArgs::from_json(args)?)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "cond_format" => {
            let targets = str_list(&args["targets"]).into_iter().chain(str_list(&args["target"])).collect::<Vec<_>>();
            let (bytes, rep) = rules::cond_format(first()?, &targets, sheet, &rules::CondArgs::from_json(args)?)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "chart" => {
            let (bytes, rep) = charts::chart(first()?, &charts::ChartArgs::from_json(args)?, sheet)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "create" => {
            let sheets: Vec<String> = match &args["sheets"] {
                Value::String(s) => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
                Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                _ => vec![],
            };
            let edits = if args["edits"].is_null() { vec![] } else { edit::parse_edits(&args["edits"], None)? };
            let (_, bytes, rep) = layout::create(&sheets, &edits)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "columns" => {
            let targets = str_list(&args["targets"]).into_iter().chain(str_list(&args["target"])).collect::<Vec<_>>();
            let width = match &args["width"] {
                Value::Number(n) => n.as_f64(),
                Value::String(s) if s.eq_ignore_ascii_case("default") => Some(0.0),
                _ => None,
            };
            let (bytes, rep) = layout::columns(
                first()?,
                &targets,
                sheet,
                width,
                args["autofit"].as_bool().unwrap_or(false),
                args["hidden"].as_bool(),
            )?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "freeze" => {
            let c = args["cell"].as_str().or(args["target"].as_str()).unwrap_or("none");
            let (bytes, rep) = layout::freeze(first()?, c, sheet)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "merge" | "unmerge" => {
            let targets = str_list(&args["targets"]).into_iter().chain(str_list(&args["target"])).collect::<Vec<_>>();
            let (bytes, rep) = layout::merge(
                first()?,
                &targets,
                sheet,
                op == "unmerge",
                args["center"].as_bool().unwrap_or(false),
                args["discard"].as_bool().unwrap_or(false),
            )?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "define_name" => {
            let name = args["name"].as_str().ok_or_else(|| E("define_name needs `name`".into()))?;
            let refers_to = args["refers_to"].as_str().or(args["ref"].as_str()).or(args["target"].as_str());
            let a = names::NameArgs {
                name,
                refers_to,
                scope: args["scope"].as_str(),
                sheet,
                remove: args["remove"].as_bool().unwrap_or(false),
                force: args["force"].as_bool().unwrap_or(false),
            };
            let (bytes, rep) = names::define_name(first()?, &a, recalc)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "note" | "notes" => {
            // {cell, text} or {notes: [{cell, text}]}; remove: true deletes.
            let remove = args["remove"].as_bool().unwrap_or(false);
            let one = |v: &Value| -> R<notes::NoteSpec> {
                let cell =
                    v["cell"].as_str().or(v["target"].as_str()).ok_or_else(|| E("a note needs `cell`".into()))?;
                let text = if remove || v["remove"].as_bool() == Some(true) {
                    None
                } else {
                    Some(
                        v["text"]
                            .as_str()
                            .ok_or_else(|| E(format!("{cell}: a note needs `text` (or remove)")))?
                            .to_string(),
                    )
                };
                Ok(notes::NoteSpec { cell: cell.to_string(), text })
            };
            let specs = match args["notes"].as_array() {
                Some(a) => a.iter().map(one).collect::<R<Vec<_>>>()?,
                None => vec![one(args)?],
            };
            let (bytes, rep) = notes::notes(first()?, &specs, args["author"].as_str(), sheet)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "table" | "create_table" => {
            let target = args["target"]
                .as_str()
                .or(args["range"].as_str())
                .ok_or_else(|| E("table needs `target`: the range with its header row, e.g. Sales!A1:D20".into()))?;
            let a = tables::TableArgs {
                target,
                sheet,
                name: args["name"].as_str(),
                style: args["style"].as_str(),
                totals: args["totals"].as_bool().unwrap_or(false),
            };
            let (bytes, rep) = tables::create_table(first()?, &a, recalc)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "rows" => {
            let targets = str_list(&args["targets"]).into_iter().chain(str_list(&args["target"])).collect::<Vec<_>>();
            let height = match &args["height"] {
                Value::String(s) if s.eq_ignore_ascii_case("default") => Some(-1.0),
                v => v.as_f64(),
            };
            let (bytes, rep) = visibility::rows(first()?, &targets, sheet, args["hidden"].as_bool(), height)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "sheet_visibility" | "hide_sheet" | "show_sheet" => {
            let name = sheet.ok_or_else(|| E(format!("{op} needs `sheet`")))?;
            let state = match op {
                "hide_sheet" => args["state"].as_str().unwrap_or("hidden"),
                "show_sheet" => "visible",
                _ => args["state"]
                    .as_str()
                    .ok_or_else(|| E("sheet_visibility needs `state`: visible, hidden or veryHidden".into()))?,
            };
            let (bytes, rep) = visibility::sheet_visibility(first()?, name, state)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "link" | "links" | "hyperlink" => {
            let remove = args["remove"].as_bool().unwrap_or(false);
            let one = |v: &Value| -> R<links::LinkSpec> {
                let cell = v["cell"].as_str().ok_or_else(|| E("a link needs `cell`".into()))?;
                let target = if remove || v["remove"].as_bool() == Some(true) {
                    None
                } else {
                    Some(
                        v["target"]
                            .as_str()
                            .or(v["url"].as_str())
                            .ok_or_else(|| E(format!("{cell}: a link needs `target` (or remove)")))?
                            .to_string(),
                    )
                };
                Ok(links::LinkSpec {
                    cell: cell.to_string(),
                    target,
                    text: v["text"].as_str().map(str::to_string),
                    tooltip: v["tooltip"].as_str().map(str::to_string),
                })
            };
            let specs = match args["links"].as_array() {
                Some(a) => a.iter().map(one).collect::<R<Vec<_>>>()?,
                None => vec![one(args)?],
            };
            let (bytes, rep) = links::links(first()?, &specs, sheet, args["style"].as_bool().unwrap_or(true))?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "image" | "insert_image" => {
            let pic =
                inputs.get(1).copied().ok_or_else(|| E("image needs the picture file as the second input".into()))?;
            let at = args["at"]
                .as_str()
                .or(args["cell"].as_str())
                .ok_or_else(|| E("image needs `at`: the top-left cell, e.g. Sales!E2".into()))?;
            let px = |k: &str| args[k].as_u64().map(|v| v as u32);
            let a = images::ImageArgs {
                at,
                sheet,
                width: px("width"),
                height: px("height"),
                name: args["name"].as_str(),
                alt: args["alt"].as_str(),
            };
            let (bytes, rep) = images::insert_image(first()?, pic, &a)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "rename_sheet" => {
            let old = args["sheet"]
                .as_str()
                .or(args["from"].as_str())
                .ok_or_else(|| E("rename_sheet needs `sheet` (current name)".into()))?;
            let new = args["name"]
                .as_str()
                .or(args["to"].as_str())
                .ok_or_else(|| E("rename_sheet needs `name` (new name)".into()))?;
            let (bytes, rep) = rename_sheet(first()?, old, new, recalc)?;
            CallResult { text: report_text(&rep), json: rep, bytes: Some(bytes) }
        }
        "features" => {
            let only: Vec<String> = match &args["only"] {
                Value::String(s) => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
                Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                _ => vec![],
            };
            let v = features::features(first()?, sheet, &only)?;
            CallResult { text: features::features_text(&v), json: v, bytes: None }
        }
        "xml" => {
            let v = features::raw_xml(
                first()?,
                args["part"].as_str().or(args["target"].as_str()),
                sheet,
                args["offset"].as_u64().unwrap_or(0) as usize,
                args["max_chars"].as_u64().unwrap_or(20_000) as usize,
            )?;
            CallResult { text: features::raw_xml_text(&v), json: v, bytes: None }
        }
        "audit" => {
            let since = inputs.get(1).copied();
            let v = audit::audit(
                first()?,
                args["target"].as_str(),
                sheet,
                since,
                args["max_cells"].as_u64().unwrap_or(60) as usize,
                args["all"].as_bool().unwrap_or(false),
            )?;
            CallResult { text: audit::audit_text(&v), json: v, bytes: None }
        }
        "model" => {
            let v = check::model(
                first()?,
                sheet.or(args["target"].as_str()),
                args["max_rows"].as_u64().unwrap_or(120) as usize,
            )?;
            CallResult { text: check::model_text(&v), json: v, bytes: None }
        }
        "check" => {
            let since = inputs.get(1).copied();
            let v = check::check(
                first()?,
                since,
                sheet.or(args["target"].as_str()),
                args["max_cells"].as_u64().unwrap_or(60) as usize,
            )?;
            CallResult { text: check::check_text(&v), json: v, bytes: None }
        }
        "find" => {
            let terms: Vec<String> = args["terms"]
                .as_array()
                .map(|a| {
                    a.iter().filter_map(|t| t.as_str().map(str::to_string).or_else(|| Some(t.to_string()))).collect()
                })
                .unwrap_or_default();
            let v = find::find(first()?, &terms, sheet, args["max_cells"].as_u64().unwrap_or(30) as usize)?;
            CallResult { text: find::find_text(&v), json: v, bytes: None }
        }
        "audit_written" => {
            if inputs.len() != 2 {
                return Err(E("audit_written needs the file before and after a write".into()));
            }
            let d = diff::diff_keep(inputs[0], inputs[1], 0)?;
            let v = audit::new_on_cells(inputs[0], inputs[1], &diff::changed_cells(&d))?
                .unwrap_or_else(|| json!({"count": 0, "findings": [], "scope": "new since the earlier file"}));
            let text = if v["count"] == json!(0) {
                String::new()
            } else {
                audit::audit_text(&v).replacen("audit:", "audit of the cells you wrote:", 1)
            };
            CallResult { text, json: v, bytes: None }
        }
        "errors" => {
            let v = inspect::errors(first()?, args["max_cells"].as_u64().unwrap_or(200) as usize)?;
            CallResult { text: inspect::errors_text(&v), json: v, bytes: None }
        }
        "trace" => {
            let t = args["target"].as_str().ok_or_else(|| E("trace needs a target cell".into()))?;
            let v = inspect::trace(
                first()?,
                t,
                sheet,
                args["direction"].as_str() == Some("dependents"),
                args["depth"].as_u64().unwrap_or(1) as usize,
                args["max_cells"].as_u64().unwrap_or(100) as usize,
            )?;
            CallResult { text: inspect::trace_text(&v), json: v, bytes: None }
        }
        "goal_seek" => {
            let set = args["set_cell"].as_str().ok_or_else(|| E("goal_seek needs set_cell".into()))?;
            let ch = args["changing"].as_str().ok_or_else(|| E("goal_seek needs changing".into()))?;
            let to = args["to"].as_f64().ok_or_else(|| E("goal_seek needs a numeric `to`".into()))?;
            let v = inspect::goal_seek(first()?, set, to, ch, sheet)?;
            CallResult { text: inspect::goal_seek_text(&v), json: v, bytes: None }
        }
        "diff" => {
            if inputs.len() != 2 {
                return Err(E("diff needs two files".into()));
            }
            let allow: Vec<String> = str_list(&args["allow"]);
            let mut v =
                diff::diff_allow(inputs[0], inputs[1], args["max_cells"].as_u64().unwrap_or(200) as usize, &allow)?;
            if let Some(o) = v.as_object_mut() {
                o.remove("_changed");
            }
            CallResult { text: diff::diff_text(&v), json: v, bytes: None }
        }
        _ => return Err(E(format!("unknown op {op:?}"))),
    })
}

/// A string or array of strings as a list.
fn str_list(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        _ => vec![],
    }
}

/// [`call`] with JSON-encoded args, for FFI.
pub fn call_json(op: &str, inputs: &[&[u8]], args_json: &str) -> R<CallResult> {
    let args: Value = if args_json.trim().is_empty() { json!({}) } else { serde_json::from_str(args_json)? };
    call(op, inputs, &args)
}
