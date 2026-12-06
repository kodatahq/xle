//! Insert > Table: turn a range with a header row into an Excel table (ListObject), with an
//! optional totals row.

use crate::util::{err, quote_sheet, E, R};
use serde_json::{json, Value};
use xle_core::tables::{escape_column, subtotal_code, NewTable, TotalsCell};
use xle_core::{CellRef, CellValue, Range};

pub struct TableArgs<'a> {
    /// `Sales!A1:D20`, or one cell of the block (`Sales!A1`): the block around it is used, as
    /// Excel's Ctrl+T does.
    pub target: &'a str,
    pub sheet: Option<&'a str>,
    pub name: Option<&'a str>,
    pub style: Option<&'a str>,
    /// Add a totals row under the data: "Total" in the first column, a sum under the last
    /// column when it holds numbers (Excel's default; other columns can be set in Excel).
    pub totals: bool,
}

pub const DEFAULT_STYLE: &str = "TableStyleMedium2";

pub fn create_table(bytes: &[u8], a: &TableArgs, recalc_on_open: bool) -> R<(Vec<u8>, Value)> {
    let mut d = crate::Doc::open(bytes.to_vec())?;
    d.wb.options.recalc_on_open = recalc_on_open;
    let res = crate::read::resolve(&mut d.wb, &d.meta, a.target, a.sheet)?;
    if res.kind == "table" {
        return err(format!("{} is already a table", a.target));
    }
    let sheet = res.sheet.clone();
    let mut range = res.range;
    if range.first == range.last {
        range = current_region(&mut d.wb, &sheet, range.first)?;
    }
    // A range from a whole-column target (A:D) is cut to the used rows.
    if let Some(dim) = d.wb.dimension(&sheet)? {
        range.last.row = range.last.row.min(dim.last.row.max(range.first.row));
    }
    // Totals row: the row under the data must be empty in the table's columns.
    let mut totals = None;
    let mut totals_cells: Vec<(CellRef, Option<String>, Option<String>)> = vec![]; // (cell, label, formula)
    let name = match a.name {
        Some(n) => n.trim().to_string(),
        None => {
            let taken: Vec<String> = d.wb.tables()?.into_iter().map(|t| t.name.to_ascii_lowercase()).collect();
            (1..).map(|i| format!("Table{i}")).find(|n| !taken.contains(&n.to_ascii_lowercase())).unwrap()
        }
    };
    let headers = d.wb.table_headers(&sheet, range)?;
    if a.totals {
        let row = range.last.row + 1;
        for col in range.first.col..=range.last.col {
            let at = CellRef { row, col };
            let c = d.wb.get_cell(&sheet, &at.to_a1())?;
            if c.value != CellValue::Empty || c.formula.is_some() {
                return err(format!(
                    "{}!{} is not empty: the totals row goes in the row under the data ({row}); clear it or leave out totals",
                    quote_sheet(&sheet),
                    at.to_a1()
                ));
            }
        }
        let mut spec = vec![];
        for (i, col) in (range.first.col..=range.last.col).enumerate() {
            let at = CellRef { row, col };
            // As Excel: "Total" in the first column, a sum under the last column if it holds numbers.
            let last = i + 1 == headers.len();
            let numeric = last && column_is_numeric(&mut d.wb, &sheet, col, range.first.row + 1, range.last.row)?;
            let cell = if numeric && (i > 0 || headers.len() == 1) {
                let code = subtotal_code("sum").unwrap();
                let f = format!("SUBTOTAL({code},{name}[{}])", escape_column(&headers[i]));
                totals_cells.push((at, None, Some(f)));
                TotalsCell::Function("sum".into())
            } else if i == 0 {
                totals_cells.push((at, Some("Total".into()), None));
                TotalsCell::Label("Total".into())
            } else {
                TotalsCell::None
            };
            spec.push(cell);
        }
        totals = Some(spec);
        range.last.row = row;
    }
    let style = a.style.unwrap_or(DEFAULT_STYLE).to_string();
    if !style.starts_with("TableStyle") || style.contains(char::is_whitespace) {
        return err(format!(
            "style {style:?}: use a built-in table style such as TableStyleMedium2, TableStyleLight9 or TableStyleDark1"
        ));
    }
    let t = NewTable { name: name.clone(), range, style: style.clone(), totals };
    let part = d.wb.add_table(&sheet, &t)?;
    let mut changes = vec![];
    // Header cells hold text, as Excel makes them: a number or TRUE becomes its text.
    for (i, col) in (range.first.col..=range.last.col).enumerate() {
        let a1 = CellRef { row: range.first.row, col }.to_a1();
        let before = d.wb.get_cell(&sheet, &a1)?.value;
        if !matches!(before, CellValue::String(_)) {
            d.wb.set_value(&sheet, &a1, CellValue::String(headers[i].clone()))?;
            changes.push(json!({"cell": format!("{}!{a1}", quote_sheet(&sheet)), "before": crate::util::value_json(&before, None, &d.meta), "after": headers[i]}));
        }
    }
    for (at, label, formula) in &totals_cells {
        let a1 = at.to_a1();
        if let Some(l) = label {
            d.wb.set_value(&sheet, &a1, CellValue::String(l.clone()))?;
            changes.push(json!({"cell": format!("{}!{a1}", quote_sheet(&sheet)), "before": null, "after": l}));
        }
        if let Some(f) = formula {
            d.wb.set_formula(&sheet, &a1, f)?;
            changes.push(json!({"cell": format!("{}!{a1}", quote_sheet(&sheet)), "before": null, "after": {"f": format!("={f}")}}));
        }
    }
    let out = d.wb.save()?;
    let mut report = json!({
        "table_created": {
            "name": name,
            "sheet": sheet,
            "ref": range.to_a1(),
            "columns": headers,
            "style": style,
            "totals_row": a.totals,
            "part": part,
        },
        "cells_set": changes.len(),
        "changes": changes,
        "settings_changed": ["tableParts", "tables"],
    });
    crate::add_notes(&mut report, d.wb.take_notes());
    if !totals_cells.is_empty() {
        let (b2, c) = crate::recalc(bytes, &out, recalc_on_open)?;
        report["recalc"] = c;
        return Ok((b2, report));
    }
    Ok((out, report))
}

/// Every non-empty cell of `col` in rows `r1..=r2` is a number (and there is at least one).
fn column_is_numeric(wb: &mut xle_core::Workbook, sheet: &str, col: u32, r1: u32, r2: u32) -> R<bool> {
    let cells = wb.cells_in(sheet, Range { first: CellRef { row: r1, col }, last: CellRef { row: r2, col } })?;
    let mut any = false;
    for (_, c) in cells {
        match c.value {
            CellValue::Number(_) => any = true,
            CellValue::Empty => {}
            _ => return Ok(false),
        }
    }
    Ok(any)
}

/// The block of non-empty cells around `at` (Excel's current region, as Ctrl+T picks it):
/// grown one row or column at a time while the next row or column has a value next to it.
fn current_region(wb: &mut xle_core::Workbook, sheet: &str, at: CellRef) -> R<Range> {
    let mut r = Range { first: at, last: at };
    let filled = |wb: &mut xle_core::Workbook, rg: Range| -> R<bool> {
        Ok(wb.cells_in(sheet, rg)?.iter().any(|(_, c)| c.value != CellValue::Empty || c.formula.is_some()))
    };
    loop {
        let mut grew = false;
        // Down / up / right / left, each checked on the row or column next to the block.
        if r.last.row < 1_048_576
            && filled(
                wb,
                Range {
                    first: CellRef { row: r.last.row + 1, col: r.first.col.saturating_sub(1).max(1) },
                    last: CellRef { row: r.last.row + 1, col: r.last.col + 1 },
                },
            )?
        {
            r.last.row += 1;
            grew = true;
        }
        if r.first.row > 1
            && filled(
                wb,
                Range {
                    first: CellRef { row: r.first.row - 1, col: r.first.col.saturating_sub(1).max(1) },
                    last: CellRef { row: r.first.row - 1, col: r.last.col + 1 },
                },
            )?
        {
            r.first.row -= 1;
            grew = true;
        }
        if r.last.col < 16_384
            && filled(
                wb,
                Range {
                    first: CellRef { row: r.first.row.saturating_sub(1).max(1), col: r.last.col + 1 },
                    last: CellRef { row: r.last.row + 1, col: r.last.col + 1 },
                },
            )?
        {
            r.last.col += 1;
            grew = true;
        }
        if r.first.col > 1
            && filled(
                wb,
                Range {
                    first: CellRef { row: r.first.row.saturating_sub(1).max(1), col: r.first.col - 1 },
                    last: CellRef { row: r.last.row + 1, col: r.first.col - 1 },
                },
            )?
        {
            r.first.col -= 1;
            grew = true;
        }
        if !grew {
            break;
        }
    }
    if r.first == r.last {
        return Err(E(format!(
            "{}!{} has no data around it; give the table's range, e.g. {}!A1:D20",
            quote_sheet(sheet),
            at.to_a1(),
            quote_sheet(sheet)
        )));
    }
    Ok(r)
}

/// Text report for the CLI and MCP.
pub fn report_text(rep: &Value) -> String {
    let Some(t) = rep.get("table_created") else { return String::new() };
    let cols: Vec<&str> = t["columns"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
    let mut s = format!(
        "table {} created on {}!{} ({} column(s): {}; style {}{})\n",
        t["name"].as_str().unwrap_or(""),
        quote_sheet(t["sheet"].as_str().unwrap_or("")),
        t["ref"].as_str().unwrap_or(""),
        cols.len(),
        cols.join(", "),
        t["style"].as_str().unwrap_or(""),
        if t["totals_row"] == json!(true) { "; totals row" } else { "" }
    );
    if rep.get("recalc").is_some() {
        s.push_str(&crate::recalc_text(&rep["recalc"]));
    }
    s
}

/// Excel's table auto-expansion: a value typed in the column just right of a table (in its
/// header, data or totals rows) adds that column to the table, and a value typed in the row
/// just below a table without a totals row adds that row. `written` holds the cells an edit
/// gave a value or formula, as (sheet, cell). Grows each table touched and returns one
/// report entry per table plus notes.
pub fn auto_extend(wb: &mut xle_core::Workbook, written: &[(String, CellRef)]) -> R<(Vec<Value>, Vec<String>)> {
    use xle_core::cellref::{MAX_COL, MAX_ROW};
    use xle_core::tables::GrownColumn;
    let mut out = vec![];
    let mut notes = vec![];
    if written.is_empty() {
        return Ok((out, notes));
    }
    let names = wb.sheet_names();
    let tables = wb.tables()?;
    for t in &tables {
        let Some(sheet) = names.get(t.sheet).cloned() else { continue };
        // Written cells by column and by row, so each step below looks at one column or row.
        let mut by_col: std::collections::HashMap<u32, Vec<u32>> = Default::default();
        let mut by_row: std::collections::HashMap<u32, Vec<u32>> = Default::default();
        for (_, c) in written.iter().filter(|(s, _)| s.eq_ignore_ascii_case(&sheet)) {
            by_col.entry(c.col).or_default().push(c.row);
            by_row.entry(c.row).or_default().push(c.col);
        }
        if by_col.is_empty() {
            continue;
        }
        let overlaps_other = |r: Range| {
            tables.iter().any(|o| {
                o.part != t.part
                    && o.sheet == t.sheet
                    && o.range.first.row <= r.last.row
                    && r.first.row <= o.range.last.row
                    && o.range.first.col <= r.last.col
                    && r.first.col <= o.range.last.col
            })
        };
        let mut range = t.range;
        let mut new_cols: Vec<u32> = vec![];
        let mut new_rows: Vec<u32> = vec![];
        loop {
            let c = range.last.col + 1;
            let strip = Range {
                first: CellRef { row: range.first.row, col: c },
                last: CellRef { row: range.last.row, col: c },
            };
            if c <= MAX_COL
                && by_col.get(&c).is_some_and(|v| v.iter().any(|r| *r >= range.first.row && *r <= range.last.row))
                && !overlaps_other(strip)
            {
                range.last.col = c;
                new_cols.push(c);
                continue;
            }
            let r = range.last.row + 1;
            let strip = Range {
                first: CellRef { row: r, col: range.first.col },
                last: CellRef { row: r, col: range.last.col },
            };
            if t.totals_rows == 0
                && r <= MAX_ROW
                && by_row.get(&r).is_some_and(|v| v.iter().any(|c| *c >= range.first.col && *c <= range.last.col))
                && !overlaps_other(strip)
            {
                range.last.row = r;
                new_rows.push(r);
                continue;
            }
            break;
        }
        if new_cols.is_empty() && new_rows.is_empty() {
            continue;
        }
        let q = quote_sheet(&sheet);
        // New columns: names from the header cells (Excel writes ColumnN into an empty one and
        // makes a repeated name unique), totals-row cells as label / custom formula.
        let mut taken: Vec<String> = t.columns.iter().map(|c| c.to_ascii_lowercase()).collect();
        let mut cols: Vec<GrownColumn> = vec![];
        let mut renamed: Vec<String> = vec![];
        let mut refused = None;
        for &c in &new_cols {
            let idx = c - t.range.first.col + 1;
            let mut name = format!("Column{idx}");
            if t.header_rows > 0 {
                let at = CellRef { row: range.first.row, col: c };
                let cell = wb.get_cell(&sheet, &at.to_a1())?;
                if cell.formula.is_some() {
                    refused = Some(format!(
                        "{q}!{} holds a formula, and a table's header cells hold text: table {} was not extended (write the column name there to add the column)",
                        at.to_a1(),
                        t.display_name
                    ));
                    break;
                }
                let typed = match &cell.value {
                    CellValue::String(s) => s.trim().to_string(),
                    CellValue::Number(n) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{}", *n as i64),
                    CellValue::Number(n) => n.to_string(),
                    CellValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
                    _ => String::new(),
                };
                if !typed.is_empty() {
                    name = typed;
                }
                let base = name.clone();
                let mut k = 2;
                while taken.contains(&name.to_ascii_lowercase()) {
                    name = format!("{base}{k}");
                    k += 1;
                }
                if cell.value != CellValue::String(name.clone()) {
                    wb.set_value(&sheet, &at.to_a1(), CellValue::String(name.clone()))?;
                    renamed.push(format!("{q}!{} = {name:?}", at.to_a1()));
                }
                // The header look: the format of the header cell to the left, when this one has none.
                copy_style_if_plain(wb, &sheet, CellRef { row: at.row, col: c - 1 }, at)?;
            }
            taken.push(name.to_ascii_lowercase());
            let mut gc = GrownColumn { name, totals: TotalsCell::None, totals_formula: None };
            if t.totals_rows > 0 {
                let at = CellRef { row: range.last.row, col: c };
                let cell = wb.get_cell(&sheet, &at.to_a1())?;
                if let Some(f) = &cell.formula {
                    gc.totals_formula = Some(f.trim_start_matches('=').to_string());
                } else if let CellValue::String(s) = &cell.value {
                    gc.totals = TotalsCell::Label(s.clone());
                }
                copy_style_if_plain(wb, &sheet, CellRef { row: at.row, col: c - 1 }, at)?;
            }
            cols.push(gc);
        }
        if let Some(n) = refused {
            notes.push(n);
            continue;
        }
        // New rows take the format of the row above, as in Excel; a formula column is not
        // filled in for them (Excel does it only for calculated columns).
        let mut unfilled: Vec<String> = vec![];
        for &r in &new_rows {
            for c in range.first.col..=range.last.col {
                let at = CellRef { row: r, col: c };
                let above = CellRef { row: r - 1, col: c };
                copy_style_if_plain(wb, &sheet, above, at)?;
                if r - 1 > range.first.row + t.header_rows.saturating_sub(1)
                    && wb.get_cell(&sheet, &above.to_a1())?.formula.is_some()
                    && wb.get_cell(&sheet, &at.to_a1())?.formula.is_none()
                    && wb.get_cell(&sheet, &at.to_a1())?.value == CellValue::Empty
                {
                    unfilled.push(at.to_a1());
                }
            }
        }
        wb.grow_table(&t.name, range, &cols)?;
        let mut what = vec![];
        if !cols.is_empty() {
            let n: Vec<String> = cols.iter().map(|c| format!("{:?}", c.name)).collect();
            what.push(format!("column{} {}", if n.len() > 1 { "s" } else { "" }, n.join(", ")));
        }
        if !new_rows.is_empty() {
            what.push(format!("{} row(s)", new_rows.len()));
        }
        out.push(json!({
            "table": t.display_name,
            "sheet": sheet,
            "from": t.range.to_a1(),
            "to": range.to_a1(),
            "columns_added": cols.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
            "rows_added": new_rows.len(),
            "added": what.join(" and "),
        }));
        if !renamed.is_empty() {
            notes
                .push(format!("table header cell(s) written so each column has a unique name: {}", renamed.join(", ")));
        }
        if !unfilled.is_empty() {
            notes.push(format!(
                "the new table row(s) leave {} empty while the row above has a formula there; fill them if they should compute (xlsx_fill_down / xle fill)",
                unfilled.iter().map(|a| format!("{q}!{a}")).collect::<Vec<_>>().join(", ")
            ));
        }
    }
    Ok((out, notes))
}

/// Give `to` the cell format of `from` when `to` has none.
fn copy_style_if_plain(wb: &mut xle_core::Workbook, sheet: &str, from: CellRef, to: CellRef) -> R<()> {
    if from.col == 0 || from.row == 0 {
        return Ok(());
    }
    if wb.effective_style(sheet, &to.to_a1())?.unwrap_or(0) != 0 {
        return Ok(());
    }
    if let Some(x) = wb.effective_style(sheet, &from.to_a1())?.filter(|x| *x != 0) {
        wb.set_style(sheet, &to.to_a1(), x)?;
    }
    Ok(())
}

/// Text lines for tables grown by an edit.
pub fn extended_text(rep: &Value) -> String {
    let mut s = String::new();
    for t in rep["tables_extended"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "table {} extended to {}!{} (was {}; added {}), as Excel does when you type next to a table (extend_tables=false, or --no-extend-tables, leaves it as it was)\n",
            t["table"].as_str().unwrap_or(""),
            quote_sheet(t["sheet"].as_str().unwrap_or("")),
            t["to"].as_str().unwrap_or(""),
            t["from"].as_str().unwrap_or(""),
            t["added"].as_str().unwrap_or(""),
        ));
    }
    s
}
