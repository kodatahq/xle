//! Batch edits (`set_cells`) and template filling (`fill_template`).

use crate::meta::Meta;
use crate::read::resolve;
use crate::util::{cell_brief, err, iso_to_serial, num, quote_sheet, E, R};
use serde_json::{json, Value};
use xle_core::formula::shift_formula;
use xle_core::{CellRef, CellValue, Range, Workbook};

/// The formula text (without `=`) if the JSON value is a formula.
fn formula_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => s.strip_prefix('=').filter(|f| !f.trim().is_empty()).map(|f| f.trim().to_string()),
        Value::Object(o) => o.get("formula").and_then(|f| f.as_str()).map(|f| {
            let f = f.trim();
            f.strip_prefix('=').unwrap_or(f).to_string()
        }),
        _ => None,
    }
}

/// Edits for Excel's fill down (Ctrl+D) / fill right (Ctrl+R) over `target`.
/// With `formula`, the whole range gets it with relative references adjusted
/// from the top-left cell. Without, the first row (or column, for `right`) is
/// the source: its formulas are copied with adjusted references and its
/// constants copied as-is into the rest of the range.
pub fn fill_specs(
    wb: &mut Workbook,
    meta: &Meta,
    target: &str,
    sheet: Option<&str>,
    formula: Option<&str>,
    right: bool,
) -> R<(Vec<EditSpec>, usize)> {
    let res = resolve(wb, meta, target, sheet).map_err(|x| E(format!("{target}: {x}")))?;
    let mut r: Range = res.range;
    if res.kind == "table" {
        r.first.row = res.data_first_row.unwrap_or(r.first.row);
        r.last.row = res.data_last_row.unwrap_or(r.last.row);
    }
    let q = quote_sheet(&res.sheet);
    if let Some(f) = formula {
        let f = f.trim();
        let f = f.strip_prefix('=').unwrap_or(f);
        return Ok((
            vec![EditSpec {
                target: format!("{q}!{}", r.to_a1()),
                sheet: None,
                value: json!({ "formula": f }),
                style: None,
            }],
            0,
        ));
    }
    let (n_src, n_len) = if right {
        (r.last.row - r.first.row + 1, r.last.col - r.first.col + 1)
    } else {
        (r.last.col - r.first.col + 1, r.last.row - r.first.row + 1)
    };
    if n_len < 2 {
        return err(format!(
            "{target}: fill {} needs a range at least 2 {} long whose first {} holds the source",
            if right { "right" } else { "down" },
            if right { "columns" } else { "rows" },
            if right { "column" } else { "row" }
        ));
    }
    let mut out = vec![];
    // Cells that already hold what the fill would write are left alone (and counted).
    let mut same = 0usize;
    for k in 0..n_src {
        let src = if right {
            CellRef { row: r.first.row + k, col: r.first.col }
        } else {
            CellRef { row: r.first.row, col: r.first.col + k }
        };
        let c = wb.get_cell(&res.sheet, &src.to_a1())?;
        for d in 1..n_len {
            let at = if right {
                CellRef { row: src.row, col: src.col + d }
            } else {
                CellRef { row: src.row + d, col: src.col }
            };
            let cur = wb.get_cell(&res.sheet, &at.to_a1())?;
            let value = match &c.formula {
                Some(f) => {
                    let (dr, dc) = if right { (0, d as i64) } else { (d as i64, 0) };
                    let nf = shift_formula(f, dr, dc);
                    if cur.formula.as_deref() == Some(nf.as_str()) {
                        same += 1;
                        continue;
                    }
                    json!({ "formula": nf })
                }
                None if cur.formula.is_none() && cur.value == c.value => {
                    same += 1;
                    continue;
                }
                None => match &c.value {
                    CellValue::Empty => Value::Null,
                    CellValue::Number(n) => json!(n),
                    CellValue::Bool(b) => json!(b),
                    CellValue::String(s) => json!({ "text": s }),
                    CellValue::Error(e) => json!({ "error": e }),
                },
            };
            out.push(EditSpec { target: format!("{q}!{}", at.to_a1()), sheet: None, value, style: None });
        }
    }
    Ok((out, same))
}

const MAX_REPORT: usize = 200;

#[derive(Debug, Clone, Default)]
pub struct EditSpec {
    /// Cell, range, defined name, table column (`T[Col]`), optionally `Sheet!`-qualified.
    pub target: String,
    pub sheet: Option<String>,
    /// JSON value (scalar, typed object, or array for ranges).
    pub value: Value,
    /// Formatting applied to the cells written.
    pub style: Option<crate::style::StyleSpec>,
}

enum Op {
    Value(CellValue),
    Formula(String),
    Clear,
}

/// Parse a list of `{sheet?, cell, value? | formula?}` objects. `cell` may
/// also be spelled `target`, `range` or `name`.
pub fn parse_edits(v: &Value, default_sheet: Option<&str>) -> R<Vec<EditSpec>> {
    let arr = match v {
        Value::Array(a) => a.clone(),
        Value::Object(o) if o.contains_key("edits") => return parse_edits(&o["edits"], default_sheet),
        _ => return err("edits must be a JSON array of {sheet, cell, value|formula}"),
    };
    let mut out = vec![];
    for (i, e) in arr.iter().enumerate() {
        let o = e.as_object().ok_or_else(|| E(format!("edit #{i} is not an object")))?;
        let target = ["cell", "target", "range", "name", "ref"]
            .iter()
            .find_map(|k| o.get(*k).and_then(|v| v.as_str()))
            .ok_or_else(|| E(format!("edit #{i} has no \"cell\"")))?
            .to_string();
        let value = match (o.get("formula"), o.get("value")) {
            (Some(Value::String(f)), _) => {
                let f = f.trim();
                json!({"formula": f.strip_prefix('=').unwrap_or(f)})
            }
            (Some(_), _) => return err(format!("edit #{i}: formula must be a string")),
            (None, Some(v)) => v.clone(),
            (None, None) if o.get("clear").and_then(|v| v.as_bool()) == Some(true) => Value::Null,
            (None, None) => {
                return err(format!("edit #{i} ({target}) needs \"value\" or \"formula\" (use null to clear)"))
            }
        };
        let sheet = o.get("sheet").and_then(|v| v.as_str()).or(default_sheet).map(str::to_string);
        let style = match o.get("style") {
            None | Some(Value::Null) => None,
            Some(v) => {
                Some(crate::style::StyleSpec::from_json(v).map_err(|x| E(format!("edit #{i} ({target}): {x}")))?)
            }
        };
        out.push(EditSpec { target, sheet, value, style });
    }
    Ok(out)
}

/// Turn a `{target: value}` map into edits.
pub fn fill_edits(values: &Value, default_sheet: Option<&str>) -> R<Vec<EditSpec>> {
    let o = values.as_object().ok_or_else(|| E("values must be a JSON object {name_or_cell: value}".into()))?;
    Ok(o.iter()
        .map(|(k, v)| EditSpec {
            target: k.clone(),
            sheet: default_sheet.map(str::to_string),
            value: v.clone(),
            style: None,
        })
        .collect())
}

fn to_op(v: &Value, date1904: bool) -> R<Op> {
    Ok(match v {
        Value::Null => Op::Clear,
        Value::Bool(b) => Op::Value(CellValue::Bool(*b)),
        Value::Number(n) => Op::Value(CellValue::Number(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => {
            if let Some(f) = s.strip_prefix('=') {
                if f.trim().is_empty() {
                    Op::Value(CellValue::String(s.clone()))
                } else {
                    Op::Formula(f.to_string())
                }
            } else if let Some(lit) = s.strip_prefix('\'') {
                Op::Value(CellValue::String(lit.to_string()))
            } else {
                Op::Value(CellValue::String(s.clone()))
            }
        }
        Value::Object(o) => {
            if let Some(f) = o.get("formula").and_then(|v| v.as_str()) {
                let f = f.trim();
                Op::Formula(f.strip_prefix('=').unwrap_or(f).to_string())
            } else if let Some(d) = o.get("date").and_then(|v| v.as_str()) {
                let n = iso_to_serial(d, date1904)
                    .ok_or_else(|| E(format!("bad date {d:?}; use YYYY-MM-DD or YYYY-MM-DDTHH:MM:SS")))?;
                Op::Value(CellValue::Number(n))
            } else if let Some(e) = o.get("error").and_then(|v| v.as_str()) {
                Op::Value(CellValue::Error(e.to_string()))
            } else if let Some(t) = o.get("text").and_then(|v| v.as_str()) {
                Op::Value(CellValue::String(t.to_string()))
            } else if let Some(v) = o.get("value") {
                to_op(v, date1904)?
            } else {
                return err(format!("unsupported value object {v}; use {{\"date\":…}}, {{\"formula\":…}}, {{\"error\":…}} or {{\"text\":…}}"));
            }
        }
        Value::Array(_) => return err("an array value needs a multi-cell target range"),
    })
}

/// The ISO text of a `{"date": …}` value (also nested as `{"value": {"date": …}}`).
fn date_of(v: &Value) -> Option<&str> {
    let o = v.as_object()?;
    if o.contains_key("formula") {
        return None;
    }
    match o.get("date") {
        Some(d) => d.as_str(),
        None => o.get("value").and_then(date_of),
    }
}

/// Whether number format `id` shows a date or time (built-in ids, or a custom code).
fn numfmt_is_date(id: u32, custom: &std::collections::HashMap<u32, String>) -> bool {
    match id {
        14..=22 | 45..=47 | 27..=36 | 50..=58 => true,
        _ => custom.get(&id).is_some_and(|c| crate::meta::is_date_format(c)),
    }
}

fn op_brief(op: &Op, meta: &Meta, v: &Value) -> Value {
    match op {
        Op::Clear => Value::Null,
        Op::Formula(f) => json!({"f": format!("={f}")}),
        Op::Value(CellValue::Number(n)) => match v {
            Value::Object(o) if o.contains_key("date") => o["date"].clone(),
            _ => num(*n),
        },
        Op::Value(cv) => crate::util::value_json(cv, None, meta),
    }
}

/// Apply edits to `wb`. All-or-nothing from the caller's perspective: on
/// error, discard the workbook. Returns one report entry per changed cell.
pub fn apply(wb: &mut Workbook, meta: &Meta, edits: &[EditSpec]) -> R<Value> {
    apply_with(wb, meta, edits, true)
}

/// [`apply`], choosing whether a value written next to a table grows the table
/// (`extend_tables`, Excel's AutoCorrect "Include new rows and columns in table").
pub fn apply_with(wb: &mut Workbook, meta: &Meta, edits: &[EditSpec], extend_tables: bool) -> R<Value> {
    let mut report = vec![];
    let mut written: Vec<(String, CellRef)> = vec![];
    let mut count = 0usize;
    let mut arrays = 0usize;
    let mut styler = crate::style::Styler::new();
    let mut text_numbers: Vec<String> = vec![];
    let mut date_numbers: Vec<String> = vec![];
    // Table columns given fewer values than they have rows (the rest keep their values).
    let mut short_columns: Vec<String> = vec![];
    for e in edits {
        let res = resolve(wb, meta, &e.target, e.sheet.as_deref()).map_err(|x| E(format!("{}: {}", e.target, x)))?;
        let mut r = res.range;
        if res.kind == "table" {
            // Writing to a whole table means its data body.
            r.first.row = res.data_first_row.unwrap_or(r.first.row);
            r.last.row = res.data_last_row.unwrap_or(r.last.row);
        }
        let nrows = (r.last.row - r.first.row + 1) as usize;
        let ncols = (r.last.col - r.first.col + 1) as usize;
        // Expand the value to (cell, value) pairs.
        let mut cells: Vec<(CellRef, Value)> = vec![];
        match &e.value {
            Value::Array(items) => {
                let two_d = items.iter().all(|x| x.is_array()) && !items.is_empty();
                if two_d {
                    if items.len() > nrows {
                        return err(format!("{}: {} rows given but the range has {nrows}", e.target, items.len()));
                    }
                    for (ri, row) in items.iter().enumerate() {
                        let row = row.as_array().unwrap();
                        if row.len() > ncols {
                            return err(format!(
                                "{}: row {ri} has {} values but the range has {ncols} columns",
                                e.target,
                                row.len()
                            ));
                        }
                        for (ci, v) in row.iter().enumerate() {
                            cells.push((
                                CellRef { row: r.first.row + ri as u32, col: r.first.col + ci as u32 },
                                v.clone(),
                            ));
                        }
                    }
                } else if ncols == 1 {
                    let table_col = e.target.trim_end().ends_with(']')
                        && e.target.split_once('[').is_some_and(|(t, _)| meta.find_table(t.trim()).is_some());
                    if items.len() > nrows {
                        if table_col {
                            let extra = items.len() - nrows;
                            let at = r.last.row + 1;
                            return err(format!(
                                "{}: {} values given but the table has {nrows} data row(s). Add {extra} row(s) inside the table first (xlsx_insert_rows at {}!{at} with count {extra}; CLI: insert-rows), copy its formula columns into them with xlsx_fill_down, then fill again",
                                e.target,
                                items.len(),
                                quote_sheet(&res.sheet)
                            ));
                        }
                        return err(format!(
                            "{}: {} values given but the column range has {nrows} cells",
                            e.target,
                            items.len()
                        ));
                    }
                    if table_col && items.len() < nrows {
                        let from = r.first.row + items.len() as u32;
                        short_columns.push(format!(
                            "{}: {} value(s) for {nrows} data row(s); the rest, {}!{}:{}, keep their values (pass null to clear a cell, or delete the rows with xlsx_insert_rows action=delete_rows)",
                            e.target,
                            items.len(),
                            quote_sheet(&res.sheet),
                            CellRef { row: from, col: r.first.col }.to_a1(),
                            CellRef { row: r.last.row, col: r.first.col }.to_a1()
                        ));
                    }
                    for (i, v) in items.iter().enumerate() {
                        cells.push((CellRef { row: r.first.row + i as u32, col: r.first.col }, v.clone()));
                    }
                } else if nrows == 1 {
                    if items.len() > ncols {
                        return err(format!(
                            "{}: {} values given but the row range has {ncols} cells",
                            e.target,
                            items.len()
                        ));
                    }
                    for (i, v) in items.iter().enumerate() {
                        cells.push((CellRef { row: r.first.row, col: r.first.col + i as u32 }, v.clone()));
                    }
                } else {
                    return err(format!("{}: is {nrows}x{ncols}; pass an array of row arrays", e.target));
                }
            }
            v if nrows * ncols != 1 && formula_of(v).is_some() => {
                // A formula entered into a range fills it with relative
                // references adjusted per cell, as Excel's Ctrl+Enter does.
                let f = formula_of(v).unwrap();
                for ri in 0..nrows as u32 {
                    for ci in 0..ncols as u32 {
                        let shifted = shift_formula(&f, ri as i64, ci as i64);
                        if shifted.contains("#REF!") && !f.contains("#REF!") {
                            return err(format!(
                                "{}: filling {f:?} to {} pushes a reference off the sheet",
                                e.target,
                                CellRef { row: r.first.row + ri, col: r.first.col + ci }.to_a1()
                            ));
                        }
                        cells.push((
                            CellRef { row: r.first.row + ri, col: r.first.col + ci },
                            json!({ "formula": shifted }),
                        ));
                    }
                }
            }
            v => {
                if nrows * ncols != 1 {
                    return err(format!(
                        "{} resolves to {}!{} ({} cells); pass an array (on the command line: 'A2:A4=[1,2,3]'), or target a single cell",
                        e.target,
                        quote_sheet(&res.sheet),
                        r.to_a1(),
                        nrows * ncols
                    ));
                }
                cells.push((r.first, v.clone()));
            }
        }
        let positions: Vec<CellRef> = cells.iter().map(|(c, _)| *c).collect();
        // Cells given a `{"date": …}` value: (cell, has a time of day). Excel formats a typed
        // date as a date; without one the serial shows as a plain number (45688).
        let mut dated: Vec<(CellRef, bool)> = vec![];
        for (at, v) in cells {
            let v = &v;
            let op = to_op(v, meta.date1904).map_err(|x| E(format!("{} ({}): {}", e.target, at.to_a1(), x)))?;
            let a1 = at.to_a1();
            let before = wb.get_cell(&res.sheet, &a1)?;
            // Type checks: text that Excel would have typed as a number or date, and a small number
            // written into a date-formatted cell (it shows as a 1900 date).
            match &op {
                Op::Value(CellValue::String(t))
                    if !v.as_str().is_some_and(|x| x.starts_with('\'')) && looks_numeric(t) =>
                {
                    text_numbers.push(format!("{}!{} {t:?}", quote_sheet(&res.sheet), a1));
                }
                Op::Value(CellValue::Number(n))
                    if (*n >= 1.0 && *n < 3000.0 || *n < 0.0)
                        && v.is_number()
                        && meta.is_date_style(wb.effective_style(&res.sheet, &a1)?) =>
                {
                    date_numbers.push(format!("{}!{} {}", quote_sheet(&res.sheet), a1, num(*n)));
                }
                _ => {}
            }
            match &op {
                Op::Clear => wb.clear(&res.sheet, &a1),
                // Array-style formulas, and formulas using dynamic-array functions, are stored as array
                // formulas: as a plain formula, Excel and LibreOffice would intersect its ranges with the
                // formula's row instead. One whose result is several cells becomes a spilling
                // dynamic-array formula when the results are written (calc::write_cached).
                Op::Formula(f)
                    if crate::calc::dynamic_functions(f)
                        || crate::calc::array_style(f, &|n: &str| crate::calc::name_is_multi(meta, n, 0)).is_some() =>
                {
                    arrays += 1;
                    wb.set_array_formula(&res.sheet, &a1, f)
                }
                Op::Formula(f) => wb.set_formula(&res.sheet, &a1, f),
                Op::Value(cv) => wb.set_value(&res.sheet, &a1, cv.clone()),
            }
            .map_err(|x| E(format!("{} ({}): {}", e.target, a1, x)))?;
            if !matches!(op, Op::Clear | Op::Value(CellValue::Empty)) {
                written.push((res.sheet.clone(), at));
            }
            if let (Op::Value(CellValue::Number(n)), Some(_)) = (&op, date_of(v)) {
                dated.push((at, n.fract() != 0.0));
            }
            count += 1;
            if report.len() < MAX_REPORT {
                let mut o = serde_json::Map::new();
                o.insert("cell".into(), json!(format!("{}!{}", quote_sheet(&res.sheet), a1)));
                if !e.target.eq_ignore_ascii_case(&a1) && !e.target.ends_with(&format!("!{a1}")) {
                    o.insert("via".into(), json!(e.target));
                }
                o.insert("before".into(), cell_brief(&before, meta));
                o.insert("after".into(), op_brief(&op, meta, v));
                report.push(Value::Object(o));
            }
        }
        if let Some(st) = &e.style {
            styler.apply(wb, &res.sheet, &positions, st).map_err(|x| E(format!("{}: {}", e.target, x)))?;
        }
        // A date written into a cell that has no date format gets one (an explicit
        // number_format in the edit's style wins).
        if !dated.is_empty() && !e.style.as_ref().is_some_and(|s| s.change.num_fmt.is_some()) {
            let st = wb.styles()?;
            let mut plain: [Vec<CellRef>; 2] = [vec![], vec![]];
            for (at, timed) in dated {
                let fmt = wb
                    .effective_style(&res.sheet, &at.to_a1())?
                    .and_then(|x| st.xfs.get(x as usize))
                    .map(|x| x.num_fmt);
                if !fmt.is_some_and(|id| numfmt_is_date(id, &st.num_fmts)) {
                    plain[timed as usize].push(at);
                }
            }
            for (timed, cells) in plain.iter().enumerate() {
                if cells.is_empty() {
                    continue;
                }
                let mut spec = crate::style::StyleSpec::default();
                spec.change.num_fmt = Some(if timed == 1 { "yyyy-mm-dd hh:mm:ss" } else { "yyyy-mm-dd" }.into());
                styler.apply(wb, &res.sheet, cells, &spec).map_err(|x| E(format!("{}: {}", e.target, x)))?;
            }
        }
    }
    let mut out = json!({"cells_set": count, "changes": report});
    let mut notes = short_columns;
    if extend_tables {
        let (grown, n) = crate::tables::auto_extend(wb, &written)?;
        if !grown.is_empty() {
            out["tables_extended"] = json!(grown);
        }
        notes.extend(n);
    }
    if arrays > 0 {
        out["array_formulas"] = json!(arrays);
    }
    if styler.count() > 0 {
        out["cells_styled"] = json!(styler.count());
        out["styles"] = styler.report(wb)?;
    }
    if count > MAX_REPORT {
        out["changes_omitted"] = json!(count - MAX_REPORT);
    }
    let few = |v: &[String]| {
        let mut s = v.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        if v.len() > 3 {
            s.push_str(", …");
        }
        s
    };
    if !text_numbers.is_empty() {
        notes.push(format!(
            "type: {} cell(s) got text that looks like a number, percent or date ({}). Excel would store a number there: if the task wants numbers, write the number (0.25 with --format '0%', 1234, or a date as {{\"date\":\"2025-01-31\"}} in --edits JSON with --format yyyy-mm-dd); keep text only if the task or the column's existing cells use text",
            text_numbers.len(),
            few(&text_numbers)
        ));
    }
    if !date_numbers.is_empty() {
        notes.push(format!(
            "type: {} number(s) written into date-formatted cells ({}): Excel shows them as dates in 1900. If they are not dates, set a number format (--format General or 0)",
            date_numbers.len(),
            few(&date_numbers)
        ));
    }
    if !notes.is_empty() {
        crate::add_notes(&mut out, notes);
    }
    Ok(out)
}

/// Text Excel would have typed as a number when entered: `12`, `-3.5`, `1,234`, `12%`, `$12.50`,
/// `2024-01-31`, `1e3`. Identifiers with leading zeros (`007`) are text in Excel too.
pub(crate) fn looks_numeric(t: &str) -> bool {
    let t = t.trim();
    if t.is_empty() || t.len() > 30 {
        return false;
    }
    let b = t.as_bytes();
    if b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && t.chars().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return true;
    }
    let core = t
        .trim_start_matches(['-', '+', '('])
        .trim_start_matches(['$', '€', '£'])
        .trim_end_matches(')')
        .trim_end_matches('%')
        .trim_end_matches(['€', '£'])
        .trim();
    if core.is_empty() || !core.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '.') {
        return false;
    }
    let digits: String = core.chars().filter(|c| *c != ',').collect();
    if digits.len() > 1 && digits.starts_with('0') && !digits.starts_with("0.") {
        return false;
    }
    // Thousands separators must sit every three digits.
    if core.contains(',') {
        let int = core.split('.').next().unwrap_or("");
        let groups: Vec<&str> = int.split(',').collect();
        if groups[0].is_empty() || groups[0].len() > 3 || groups[1..].iter().any(|g| g.len() != 3) {
            return false;
        }
    }
    digits.parse::<f64>().is_ok_and(|x| x.is_finite())
}
