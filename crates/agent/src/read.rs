//! Range reads: target resolution (A1 ranges, sheets, tables, defined names)
//! and compact JSON / markdown output with truncation.

use crate::meta::Meta;
use crate::util::{err, parse_area, quote_sheet, split_sheet, truncate, value_json, R};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use xle_core::cellref::{col_to_letters, MAX_COL, MAX_ROW};
use xle_core::{CellRef, Range, SheetKind, Workbook};

pub const DEFAULT_MAX_CELLS: usize = 500;
const MAX_COLS: u32 = 50;

#[derive(Debug, Clone)]
pub struct Resolved {
    pub sheet: String,
    pub range: Range,
    /// "range" | "sheet" | "table" | "name"
    pub kind: &'static str,
    /// Table column names (tables only).
    pub columns: Option<Vec<String>>,
    /// First data row for tables (after the header row).
    pub data_first_row: Option<u32>,
    /// Last data row for tables (before any totals row).
    pub data_last_row: Option<u32>,
}

pub fn default_sheet(wb: &Workbook) -> R<String> {
    wb.sheets()
        .iter()
        .find(|s| s.kind == SheetKind::Worksheet && s.state == "visible")
        .or_else(|| wb.sheets().iter().find(|s| s.kind == SheetKind::Worksheet))
        .map(|s| s.name.clone())
        .ok_or_else(|| crate::util::E("workbook has no worksheet".into()))
}

fn sheet_exact(wb: &Workbook, name: &str) -> Option<String> {
    let s = wb.sheets();
    s.iter()
        .find(|s| s.name == name)
        .or_else(|| s.iter().find(|s| s.name.eq_ignore_ascii_case(name)))
        .map(|s| s.name.clone())
}

/// The used range of a sheet: `<dimension>` when it is plausible, else
/// derived from the rows present (some writers emit `A1` for every sheet).
pub fn used_range(wb: &mut Workbook, sheet: &str) -> R<Option<Range>> {
    let (rows, _) = wb.sheet_stats(sheet)?;
    if let Some(d) = wb.dimension(sheet)? {
        if d.first != d.last || rows <= 1 {
            return Ok(Some(d));
        }
    }
    let nums = wb.row_numbers(sheet, usize::MAX)?;
    let (Some(&r1), Some(&r2)) = (nums.first(), nums.last()) else { return Ok(None) };
    // Column extent from the first and last 200 rows (full scan when small).
    let mut out: Option<Range> = None;
    let windows = if r2 - r1 < 400 { vec![(r1, r2)] } else { vec![(r1, r1 + 199), (r2 - 199, r2)] };
    for (a, b) in windows {
        let probe = Range { first: CellRef { row: a, col: 1 }, last: CellRef { row: b, col: MAX_COL } };
        for (c, _) in wb.cells_in(sheet, probe)? {
            match &mut out {
                Some(r) => r.extend(c),
                None => out = Some(Range { first: c, last: c }),
            }
        }
    }
    if let Some(r) = &mut out {
        r.last.row = r.last.row.max(r2);
    }
    Ok(out)
}

/// Clamp whole-row / whole-column areas to the used range.
fn clamp(wb: &mut Workbook, sheet: &str, mut r: Range) -> R<Range> {
    if r.last.row == MAX_ROW || r.last.col == MAX_COL {
        if let Some(u) = used_range(wb, sheet)? {
            if r.last.row == MAX_ROW {
                r.last.row = u.last.row.max(r.first.row);
            }
            if r.last.col == MAX_COL {
                r.last.col = u.last.col.max(r.first.col);
            }
        }
    }
    Ok(r)
}

/// Resolve a read/write target. Accepted forms, tried in order:
/// a table name (`Sales`), a table column (`Sales[Amount]`), a defined name,
/// `Sheet!A1:B9` (quotes for spaces: `'My sheet'!A1`), a sheet name (its used
/// range), or a bare area (`A1:B9`, `B:D`, `3:5`) on `sheet_hint` or the first
/// worksheet.
pub fn resolve(wb: &mut Workbook, meta: &Meta, target: &str, sheet_hint: Option<&str>) -> R<Resolved> {
    let target = target.trim();
    let hint = match sheet_hint {
        Some(h) => Some(sheet_exact(wb, h).ok_or_else(|| crate::util::E(format!("no sheet named {h:?}")))?),
        None => None,
    };
    // Table or table column.
    let (tname, tcol) = match target.split_once('[') {
        Some((a, b)) if b.ends_with(']') => {
            (a, Some(b.trim_end_matches(']').trim_start_matches('[').trim_end_matches(']')))
        }
        _ => (target, None),
    };
    if let Some(t) = meta.find_table(tname) {
        let data = t.data_range();
        let first_data = t.range.first.row + t.header_rows;
        if let Some(col) = tcol {
            let ci = t.columns.iter().position(|c| c.eq_ignore_ascii_case(col)).ok_or_else(|| {
                crate::util::E(format!("table {} has no column {col:?}; columns: {}", t.name, t.columns.join(", ")))
            })?;
            let c = t.range.first.col + ci as u32;
            let d = data.ok_or_else(|| crate::util::E(format!("table {} has no data rows", t.name)))?;
            return Ok(Resolved {
                sheet: t.sheet.clone(),
                range: Range { first: CellRef { row: d.first.row, col: c }, last: CellRef { row: d.last.row, col: c } },
                kind: "range",
                columns: None,
                data_first_row: None,
                data_last_row: None,
            });
        }
        return Ok(Resolved {
            sheet: t.sheet.clone(),
            range: t.range,
            kind: "table",
            columns: Some(t.columns.clone()),
            data_first_row: Some(first_data),
            data_last_row: Some(data.map(|d| d.last.row).unwrap_or(first_data.saturating_sub(1))),
        });
    }
    if let Some(n) = meta.find_name(target, hint.as_deref()) {
        let refers = n.refers_to.trim().trim_start_matches('=');
        let (sheet, area) = split_sheet(refers).ok_or_else(|| {
            crate::util::E(format!(
                "defined name {} is the formula {refers:?}, not a cell range; read or write the cells it uses instead",
                n.name
            ))
        })?;
        if area.contains(',') {
            return err(format!("defined name {} has several areas ({refers}); read them one by one", n.name));
        }
        let sheet = sheet_exact(wb, &sheet)
            .ok_or_else(|| crate::util::E(format!("name {} points to missing sheet {sheet:?}", n.name)))?;
        let range = parse_area(&area).ok_or_else(|| {
            crate::util::E(format!("defined name {} refers to {refers:?}, which is not a plain range", n.name))
        })?;
        let range = clamp(wb, &sheet, range)?;
        return Ok(Resolved { sheet, range, kind: "name", columns: None, data_first_row: None, data_last_row: None });
    }
    if let Some((s, a)) = split_sheet(target) {
        let sheet = sheet_exact(wb, &s).ok_or_else(|| crate::util::E(format!("no sheet named {s:?}")))?;
        let range = parse_area(&a).ok_or_else(|| crate::util::E(format!("bad range {a:?}")))?;
        let range = clamp(wb, &sheet, range)?;
        return Ok(Resolved { sheet, range, kind: "range", columns: None, data_first_row: None, data_last_row: None });
    }
    let unquoted = match target.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) {
        Some(t) => t.replace("''", "'"),
        None => target.to_string(),
    };
    if let Some(sheet) = sheet_exact(wb, &unquoted) {
        let range = used_range(wb, &sheet)?
            .unwrap_or(Range { first: CellRef { row: 1, col: 1 }, last: CellRef { row: 1, col: 1 } });
        return Ok(Resolved { sheet, range, kind: "sheet", columns: None, data_first_row: None, data_last_row: None });
    }
    if let Some(range) = parse_area(target) {
        let sheet = match hint {
            Some(h) => h,
            None => default_sheet(wb)?,
        };
        let range = clamp(wb, &sheet, range)?;
        return Ok(Resolved { sheet, range, kind: "range", columns: None, data_first_row: None, data_last_row: None });
    }
    let mut hints = vec![];
    let tables: Vec<&str> = meta.tables.iter().map(|t| t.name.as_str()).collect();
    if !tables.is_empty() {
        hints.push(format!("tables: {}", tables.join(", ")));
    }
    let names: Vec<&str> = meta.names.iter().filter(|n| n.is_user_facing()).map(|n| n.name.as_str()).take(20).collect();
    if !names.is_empty() {
        hints.push(format!("names: {}", names.join(", ")));
    }
    hints.push(format!("sheets: {}", wb.sheet_names().join(", ")));
    err(format!("cannot resolve {target:?} (not a table, defined name, sheet or A1 range). {}", hints.join("; ")))
}

#[derive(Debug, Clone, Default)]
pub struct ReadArgs {
    pub target: Option<String>,
    pub sheet: Option<String>,
    pub formulas: bool,
    pub formats: bool,
    /// Describe cell styles (number format, font, fill, borders, alignment).
    pub styles: bool,
    /// Rows as objects keyed by header. Default: true for tables.
    pub records: Option<bool>,
    pub max_cells: Option<usize>,
    /// Rows to skip (data rows in records mode).
    pub offset: usize,
}

impl ReadArgs {
    pub fn from_json(v: &Value) -> ReadArgs {
        ReadArgs {
            target: v["target"].as_str().or(v["range"].as_str()).map(str::to_string),
            sheet: v["sheet"].as_str().map(str::to_string),
            formulas: v["formulas"].as_bool().unwrap_or(false),
            formats: v["formats"].as_bool().unwrap_or(false),
            styles: v["styles"].as_bool().unwrap_or(false),
            records: v["records"].as_bool(),
            max_cells: v["max_cells"].as_u64().map(|n| n as usize),
            offset: v["offset"].as_u64().unwrap_or(0) as usize,
        }
    }
}

/// Group cells by number format into compact A1 ranges (vertical runs).
pub fn group_formats(f: &BTreeMap<CellRef, String>) -> Map<String, Value> {
    let mut by: BTreeMap<&str, Vec<CellRef>> = BTreeMap::new();
    for (c, code) in f {
        by.entry(code).or_default().push(*c);
    }
    let mut out = Map::new();
    for (code, mut cells) in by {
        // Vertical runs per column, then side-by-side runs with the same rows merged into rectangles.
        cells.sort_by_key(|c| (c.col, c.row));
        let mut runs: Vec<(u32, u32, u32)> = vec![]; // (first row, last row, col)
        let mut i = 0;
        while i < cells.len() {
            let mut j = i;
            while j + 1 < cells.len() && cells[j + 1].col == cells[i].col && cells[j + 1].row == cells[j].row + 1 {
                j += 1;
            }
            runs.push((cells[i].row, cells[j].row, cells[i].col));
            i = j + 1;
        }
        runs.sort();
        let mut rects: Vec<Range> = vec![];
        for (r1, r2, c) in runs {
            match rects.last_mut() {
                Some(l) if l.first.row == r1 && l.last.row == r2 && l.last.col + 1 == c => l.last.col = c,
                _ => rects.push(Range { first: CellRef { row: r1, col: c }, last: CellRef { row: r2, col: c } }),
            }
        }
        rects.sort_by_key(|r| (r.first.row, r.first.col));
        let ranges: Vec<String> = rects.iter().map(|r| r.to_a1()).collect();
        out.insert(code.to_string(), json!(ranges.join(",")));
    }
    out
}

pub fn read(wb: &mut Workbook, meta: &Meta, a: &ReadArgs) -> R<Value> {
    let res = match &a.target {
        Some(t) if !t.trim().is_empty() => resolve(wb, meta, t, a.sheet.as_deref())?,
        _ => {
            let sheet = match &a.sheet {
                Some(s) => s.clone(),
                None => default_sheet(wb)?,
            };
            resolve(wb, meta, &sheet, None)?
        }
    };
    let max_cells = a.max_cells.unwrap_or(DEFAULT_MAX_CELLS).max(1);
    let records = a.records.unwrap_or(res.kind == "table");
    let r = res.range;
    let ncols_total = r.last.col - r.first.col + 1;
    let ncols = ncols_total.min(MAX_COLS);
    let last_col = r.first.col + ncols - 1;
    let rows_allowed = (max_cells / ncols as usize).max(1) as u32;

    let mut out = Map::new();
    out.insert("sheet".into(), json!(res.sheet));
    out.insert("range".into(), json!(r.to_a1()));
    if res.kind != "range" {
        out.insert("source".into(), json!(res.kind));
    }
    if let (Some(df), Some(dl)) = (res.data_first_row, res.data_last_row) {
        out.insert("data_rows".into(), json!((dl + 1).saturating_sub(df)));
        if dl < r.last.row {
            out.insert("totals_row".into(), json!(r.last.row));
        }
    }

    // Header (records mode).
    let (header, data_first) = if records {
        match (&res.columns, res.data_first_row) {
            (Some(cols), Some(df)) => (cols.iter().take(ncols as usize).cloned().collect::<Vec<_>>(), df),
            _ => {
                let hr = Range { first: r.first, last: CellRef { row: r.first.row, col: last_col } };
                let cells = wb.cells_in(&res.sheet, hr)?;
                let mut h: Vec<String> = (r.first.col..=last_col).map(col_to_letters).collect();
                for (c, cell) in cells {
                    let v = value_json(&cell.value, cell.style, meta);
                    let s = match v {
                        Value::String(s) => s,
                        Value::Null => continue,
                        v => v.to_string(),
                    };
                    if !s.trim().is_empty() {
                        h[(c.col - r.first.col) as usize] = s.trim().to_string();
                    }
                }
                (h, r.first.row + 1)
            }
        }
    } else {
        (vec![], r.first.row)
    };
    // Make header keys unique.
    let mut header = header;
    {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for h in header.iter_mut() {
            let n = seen.entry(h.clone()).or_insert(0);
            *n += 1;
            if *n > 1 {
                *h = format!("{h}_{n}");
            }
        }
    }

    let start = data_first.saturating_add(a.offset as u32);
    let end_full = match (records, res.data_last_row) {
        (true, Some(l)) => l,
        _ => r.last.row,
    };
    let end = end_full.min(start.saturating_add(rows_allowed - 1));
    let mut formulas = Map::new();
    let mut formats: BTreeMap<CellRef, String> = BTreeMap::new();
    let mut grid: Vec<Vec<Value>> = vec![];
    if start <= end {
        let shown =
            Range { first: CellRef { row: start, col: r.first.col }, last: CellRef { row: end, col: last_col } };
        let cells = wb.cells_in(&res.sheet, shown)?;
        grid = vec![vec![Value::Null; ncols as usize]; (end - start + 1) as usize];
        for (c, cell) in &cells {
            grid[(c.row - start) as usize][(c.col - r.first.col) as usize] = value_json(&cell.value, cell.style, meta);
            if a.formulas {
                if let Some(f) = &cell.formula {
                    formulas.insert(c.to_a1(), json!(format!("={f}")));
                }
            }
            if a.formats {
                if let Some(code) = meta.numfmt_code(cell.style) {
                    formats.insert(*c, code);
                }
            }
        }
        out.insert("shown".into(), json!(shown.to_a1()));
        // Styles of every cell shown (empty cells too: a highlighted blank is information).
        if a.styles {
            let st = wb.styles()?;
            let mut by: BTreeMap<CellRef, String> = BTreeMap::new();
            let mut cache: std::collections::HashMap<u32, String> = std::collections::HashMap::new();
            for (c, xf) in wb.styles_in(&res.sheet, shown)? {
                let d = cache.entry(xf).or_insert_with(|| st.describe_xf(xf).join(", ")).clone();
                if !d.is_empty() {
                    by.insert(c, d);
                }
            }
            out.insert("styles".into(), Value::Object(group_formats(&by)));
        }
        // Merged ranges and comments touching the cells shown.
        let part = wb.sheets().iter().find(|x| x.name == res.sheet).and_then(|x| x.part.clone());
        if let Some(part) = part {
            let xml = wb.read_part(&part)?.unwrap_or_default();
            let overlaps = |r: &Range| {
                r.first.row <= shown.last.row
                    && r.last.row >= shown.first.row
                    && r.first.col <= shown.last.col
                    && r.last.col >= shown.first.col
            };
            let mg: Vec<String> =
                crate::features::merged(&xml).into_iter().filter(|r| overlaps(r)).map(|r| r.to_a1()).collect();
            if !mg.is_empty() {
                out.insert("merged".into(), json!(mg));
            }
            let mut cm = Map::new();
            for (at, who, text) in crate::features::comments(wb, &part)? {
                if shown.contains(at) {
                    let t = truncate(&text.split_whitespace().collect::<Vec<_>>().join(" "), 300);
                    let t =
                        if who.is_empty() || t.starts_with(&format!("{who}:")) { t } else { format!("[{who}] {t}") };
                    cm.insert(at.to_a1(), json!(t));
                }
            }
            if !cm.is_empty() {
                out.insert("comments".into(), Value::Object(cm));
            }
        }
    }
    if records {
        out.insert("columns".into(), json!(header));
        let recs: Vec<Value> = grid
            .iter()
            .map(|row| {
                let mut o = Map::new();
                for (h, v) in header.iter().zip(row) {
                    o.insert(h.clone(), v.clone());
                }
                Value::Object(o)
            })
            .collect();
        out.insert("records".into(), Value::Array(recs));
        out.insert("total_records".into(), json!(end_full.saturating_sub(data_first) + 1));
    } else {
        out.insert("rows".into(), json!(grid));
    }
    if a.formulas {
        out.insert("formulas".into(), Value::Object(formulas));
    }
    if a.formats {
        out.insert("formats".into(), Value::Object(group_formats(&formats)));
    }
    let row_trunc = end < end_full;
    let col_trunc = ncols < ncols_total;
    out.insert("truncated".into(), json!(row_trunc || col_trunc));
    if row_trunc {
        if records {
            out.insert("next_offset".into(), json!(a.offset as u32 + (end - start + 1)));
        } else {
            let next = Range {
                first: CellRef { row: end + 1, col: r.first.col },
                last: CellRef { row: r.last.row, col: r.last.col },
            };
            out.insert("next".into(), json!(format!("{}!{}", quote_sheet(&res.sheet), next.to_a1())));
        }
    }
    if col_trunc {
        out.insert(
            "columns_omitted".into(),
            json!(format!("{}:{}", col_to_letters(last_col + 1), col_to_letters(r.last.col))),
        );
    }
    Ok(Value::Object(out))
}

fn md_cell(v: &Value) -> String {
    let s = match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        // Float noise (907.1999999999999) shown as Excel would (907.2); JSON keeps full precision.
        Value::Number(n) if !n.is_i64() && !n.is_u64() => {
            n.as_f64().map(crate::util::num15).unwrap_or_else(|| n.to_string())
        }
        v => v.to_string(),
    };
    truncate(&s.replace('|', "\\|").replace(['\n', '\r'], " "), 100)
}

/// Render a `read` result as a markdown table.
pub fn read_markdown(v: &Value) -> String {
    let mut s = String::new();
    let sheet = v["sheet"].as_str().unwrap_or("");
    let range = v["range"].as_str().unwrap_or("");
    s.push_str(&format!("{}!{}", quote_sheet(sheet), range));
    if let Some(src) = v["source"].as_str() {
        match v["data_rows"].as_u64() {
            Some(n) => {
                let totals =
                    v["totals_row"].as_u64().map(|t| format!("; totals row {t} not shown")).unwrap_or_default();
                s.push_str(&format!(" ({src}, {n} data row{}{totals})", if n == 1 { "" } else { "s" }));
            }
            None => s.push_str(&format!(" ({src})")),
        }
    }
    if let Some(sh) = v["shown"].as_str() {
        if sh != range {
            s.push_str(&format!(", showing {sh}"));
        }
    } else {
        s.push_str(", no rows");
    }
    if let Some(n) = v["next"].as_str() {
        s.push_str(&format!(", truncated; next: {n}"));
    }
    if let Some(n) = v["next_offset"].as_u64() {
        s.push_str(&format!(", truncated; next offset: {n} of {}", v["total_records"]));
    }
    if let Some(c) = v["columns_omitted"].as_str() {
        s.push_str(&format!(", columns {c} omitted"));
    }
    s.push('\n');
    let formulas = v["formulas"].as_object();
    let first = v["shown"].as_str().and_then(Range::parse);
    let with_f = |val: &Value, at: Option<CellRef>| -> String {
        let base = md_cell(val);
        match (formulas, at) {
            (Some(f), Some(at)) => match f.get(&at.to_a1()).and_then(|x| x.as_str()) {
                Some(fx) if base.is_empty() => {
                    format!("{} → (not calculated yet)", truncate(&fx.replace('|', "\\|"), 80))
                }
                Some(fx) => format!("{} → {}", truncate(&fx.replace('|', "\\|"), 80), base),
                None => base,
            },
            _ => base,
        }
    };
    if let Some(recs) = v["records"].as_array() {
        let cols: Vec<String> = v["columns"].as_array().into_iter().flatten().map(md_cell).collect();
        s.push_str(&format!("| {} |\n", cols.join(" | ")));
        s.push_str(&format!("|{}\n", "---|".repeat(cols.len().max(1))));
        for (ri, r) in recs.iter().enumerate() {
            let o = r.as_object();
            let cells: Vec<String> = v["columns"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(ci, c)| {
                    let val = o.and_then(|o| o.get(c.as_str().unwrap_or(""))).cloned().unwrap_or(Value::Null);
                    let at = first.map(|f| CellRef { row: f.first.row + ri as u32, col: f.first.col + ci as u32 });
                    with_f(&val, at)
                })
                .collect();
            s.push_str(&format!("| {} |\n", cells.join(" | ")));
        }
    } else if let (Some(rows), Some(f)) = (v["rows"].as_array(), first) {
        let ncols = rows.first().and_then(|r| r.as_array()).map(|r| r.len()).unwrap_or(0) as u32;
        let letters: Vec<String> = (0..ncols).map(|i| col_to_letters(f.first.col + i)).collect();
        s.push_str(&format!("| | {} |\n", letters.join(" | ")));
        s.push_str(&format!("|---|{}\n", "---|".repeat(ncols as usize)));
        for (ri, r) in rows.iter().enumerate() {
            let row = f.first.row + ri as u32;
            let cells: Vec<String> = r
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(ci, val)| with_f(val, Some(CellRef { row, col: f.first.col + ci as u32 })))
                .collect();
            s.push_str(&format!("| {} | {} |\n", row, cells.join(" | ")));
        }
    }
    if let Some(m) = v["merged"].as_array() {
        let l: Vec<&str> = m.iter().filter_map(|x| x.as_str()).collect();
        s.push_str(&format!("merged: {} (value in the top-left cell)\n", l.join(", ")));
    }
    if let Some(c) = v["comments"].as_object() {
        for (k, t) in c {
            s.push_str(&format!("comment {k}: {}\n", t.as_str().unwrap_or("").replace('\n', " ")));
        }
    }
    if let Some(fm) = v["styles"].as_object() {
        if !fm.is_empty() {
            let list: Vec<String> = fm.iter().map(|(k, r)| format!("{} {}", r.as_str().unwrap_or(""), k)).collect();
            s.push_str(&format!("styles: {}\n", list.join("; ")));
        } else {
            s.push_str("styles: all cells shown have the default style\n");
        }
    }
    if let Some(fm) = v["formats"].as_object() {
        if !fm.is_empty() {
            let list: Vec<String> = fm.iter().map(|(k, r)| format!("{} `{}`", r.as_str().unwrap_or(""), k)).collect();
            s.push_str(&format!("number formats: {}\n", list.join("; ")));
        }
    }
    s
}
