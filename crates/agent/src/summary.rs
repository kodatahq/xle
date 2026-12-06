//! Token-efficient workbook overview.

use crate::meta::Meta;
use crate::util::{quote_sheet, truncate, value_json, R};
use serde_json::{json, Map, Value};
use xle_core::{CellRef, CellValue, Range, SheetKind, Workbook};

const MAX_SHEETS: usize = 40;
const MAX_NAMES: usize = 12;
const MAX_HEADER_COLS: usize = 12;

fn kind_str(k: SheetKind) -> &'static str {
    match k {
        SheetKind::Worksheet => "worksheet",
        SheetKind::Chartsheet => "chartsheet",
        SheetKind::Dialogsheet => "dialogsheet",
        SheetKind::Other => "other",
    }
}

/// Guess the header row: within the first rows of the used range, the first
/// row with at least 2 non-empty cells of which most are text.
fn header_row(wb: &mut Workbook, meta: &Meta, sheet: &str, used: Range) -> R<Option<(u32, Vec<String>)>> {
    let probe = Range {
        first: CellRef { row: used.first.row, col: used.first.col },
        last: CellRef { row: (used.first.row + 9).min(used.last.row), col: used.last.col.min(used.first.col + 60) },
    };
    let cells = wb.cells_in(sheet, probe)?;
    let mut i = 0;
    while i < cells.len() {
        let row = cells[i].0.row;
        let j = cells[i..].iter().position(|(c, _)| c.row != row).map(|p| i + p).unwrap_or(cells.len());
        let rc: Vec<_> = cells[i..j]
            .iter()
            .filter(|(_, c)| !matches!(&c.value, CellValue::String(s) if s.trim().is_empty()))
            .collect();
        let rc = &rc[..];
        let text = rc.iter().filter(|(_, c)| matches!(c.value, CellValue::String(_)) && c.formula.is_none()).count();
        if rc.len() >= 2 && text * 2 > rc.len() && text >= 2 {
            // (first col, last col, label), merging runs of identical labels.
            let mut runs: Vec<(u32, u32, String)> = vec![];
            for (r, c) in rc.iter() {
                let s = match value_json(&c.value, c.style, meta) {
                    Value::String(s) => s,
                    v => v.to_string(),
                };
                let s = truncate(&s.split_whitespace().collect::<Vec<_>>().join(" "), 24);
                match runs.last_mut() {
                    Some(l) if l.2 == s => l.1 = r.col,
                    _ => runs.push((r.col, r.col, s)),
                }
            }
            let n = runs.len();
            let mut labels: Vec<String> = runs
                .into_iter()
                .take(MAX_HEADER_COLS)
                .map(|(a, b, s)| {
                    let l = xle_core::cellref::col_to_letters;
                    if a == b {
                        format!("{}={s}", l(a))
                    } else {
                        format!("{}:{}={s}", l(a), l(b))
                    }
                })
                .collect();
            if n > MAX_HEADER_COLS {
                labels.push(format!("…+{}", n - MAX_HEADER_COLS));
            }
            return Ok(Some((row, labels)));
        }
        i = j;
    }
    Ok(None)
}

/// Build the summary as JSON (compact keys, omitted when zero/empty).
pub fn summary(wb: &mut Workbook, meta: &Meta, file_name: Option<&str>) -> R<Value> {
    let sheets = wb.sheets().to_vec();
    let mut out = Map::new();
    if let Some(f) = file_name {
        out.insert("file".into(), json!(f));
    }
    let charts = meta.count_parts(|p| p.starts_with("xl/charts/chart") && p.ends_with(".xml"));
    let pivots = meta.count_parts(|p| p.starts_with("xl/pivottables/") && p.ends_with(".xml"));
    let images = meta.count_parts(|p| p.starts_with("xl/media/"));
    let mut totals = Map::new();
    totals.insert("sheets".into(), json!(sheets.len()));
    let add = |m: &mut Map<String, Value>, k: &str, n: usize| {
        if n > 0 {
            m.insert(k.into(), json!(n));
        }
    };
    add(&mut totals, "tables", meta.tables.len());
    add(&mut totals, "charts", charts);
    add(&mut totals, "pivots", pivots);
    add(&mut totals, "images", images);
    add(&mut totals, "names", meta.names.iter().filter(|n| n.is_user_facing()).count());
    add(&mut totals, "slicers", meta.count_parts(|p| p.starts_with("xl/slicers/")));
    add(&mut totals, "external_links", meta.count_parts(|p| p.starts_with("xl/externallinks/") && p.ends_with(".xml")));
    if meta.count_parts(|p| p == "xl/vbaproject.bin") > 0 {
        totals.insert("vba".into(), json!(true));
    }
    if meta.date1904 {
        totals.insert("date1904".into(), json!(true));
    }
    out.insert("totals".into(), Value::Object(totals));

    let mut sv = vec![];
    for (i, s) in sheets.iter().enumerate().take(MAX_SHEETS) {
        let mut o = Map::new();
        o.insert("name".into(), json!(s.name));
        if s.kind != SheetKind::Worksheet {
            o.insert("kind".into(), json!(kind_str(s.kind)));
        }
        if s.state != "visible" {
            o.insert("state".into(), json!(s.state));
        }
        let ex = &meta.extras[i];
        if s.kind == SheetKind::Worksheet {
            let (rows, formulas) = wb.sheet_stats(&s.name)?;
            let used = crate::read::used_range(wb, &s.name)?;
            match used {
                Some(u) => {
                    o.insert("used".into(), json!(u.to_a1()));
                }
                None => {
                    o.insert("used".into(), Value::Null);
                }
            }
            o.insert("rows".into(), json!(rows));
            if formulas > 0 {
                o.insert("formulas".into(), json!(formulas));
            }
            if let Some(u) = used {
                let table_header_rows: Vec<u32> = ex.tables.iter().map(|&t| meta.tables[t].range.first.row).collect();
                if let Some((r, labels)) = header_row(wb, meta, &s.name, u)? {
                    if !table_header_rows.contains(&r) {
                        o.insert("header".into(), json!({"row": r, "cols": labels}));
                    }
                }
            }
            let xml = wb.read_part(s.part.as_deref().unwrap_or(""))?.unwrap_or_default();
            let tail = match memchr::memmem::rfind(&xml, b"sheetData>") {
                Some(p) => &xml[p..],
                None => &xml[..],
            };
            let n = crate::util::count_tag(tail, b"mergeCell");
            if n > 0 {
                o.insert("merged".into(), json!(n));
            }
            let n = crate::util::count_tag(tail, b"conditionalFormatting");
            if n > 0 {
                o.insert("cond_formats".into(), json!(n));
            }
            let n = crate::util::count_tag(tail, b"dataValidation");
            if n > 0 {
                o.insert("validations".into(), json!(n));
            }
        }
        if !ex.tables.is_empty() {
            let t: Vec<Value> = ex
                .tables
                .iter()
                .map(|&t| {
                    let t = &meta.tables[t];
                    let mut cols: Vec<String> =
                        t.columns.iter().take(MAX_HEADER_COLS).map(|c| truncate(c, 24)).collect();
                    if t.columns.len() > MAX_HEADER_COLS {
                        cols.push(format!("…+{}", t.columns.len() - MAX_HEADER_COLS));
                    }
                    // Data rows exclude the header and totals rows, so "how many orders" is
                    // not answered from the sheet's row count.
                    let data_rows = t.data_range().map_or(0, |d| d.last.row + 1 - d.first.row);
                    let mut j = json!({"name": t.name, "ref": t.range.to_a1(), "data_rows": data_rows, "cols": cols});
                    if t.totals_rows > 0 {
                        j["totals_row"] = json!(true);
                    }
                    j
                })
                .collect();
            o.insert("tables".into(), Value::Array(t));
        }
        for (k, n) in [("charts", ex.charts), ("pivots", ex.pivots), ("images", ex.images), ("comments", ex.comments)] {
            if n > 0 {
                o.insert(k.into(), json!(n));
            }
        }
        sv.push(Value::Object(o));
    }
    out.insert("sheets".into(), Value::Array(sv));
    if sheets.len() > MAX_SHEETS {
        out.insert("sheets_omitted".into(), json!(sheets.len() - MAX_SHEETS));
    }
    let names: Vec<Value> = meta
        .names
        .iter()
        .filter(|n| n.is_user_facing())
        .take(MAX_NAMES)
        .map(|n| {
            let mut o = Map::new();
            o.insert("name".into(), json!(n.name));
            o.insert("ref".into(), json!(truncate(&n.refers_to, 48)));
            if let Some(s) = &n.scope {
                o.insert("scope".into(), json!(s));
            }
            Value::Object(o)
        })
        .collect();
    let n_names = meta.names.iter().filter(|n| n.is_user_facing()).count();
    if !names.is_empty() {
        out.insert("names".into(), Value::Array(names));
    }
    if n_names > MAX_NAMES {
        out.insert("names_omitted".into(), json!(n_names - MAX_NAMES));
    }
    Ok(Value::Object(out))
}

/// Render the summary as compact text (fewer tokens than JSON).
pub fn summary_text(v: &Value) -> String {
    let mut s = String::new();
    let t = &v["totals"];
    if let Some(f) = v["file"].as_str() {
        s.push_str(f);
        s.push_str(": ");
    }
    let mut parts = vec![];
    if let Some(o) = t.as_object() {
        for (k, val) in o {
            match val {
                Value::Bool(true) => parts.push(k.clone()),
                Value::Number(n) => parts.push(format!("{n} {k}")),
                _ => {}
            }
        }
    }
    s.push_str(&parts.join(", "));
    s.push('\n');
    for sh in v["sheets"].as_array().into_iter().flatten() {
        let name = sh["name"].as_str().unwrap_or("");
        s.push_str(&format!("- {}", quote_sheet(name)));
        let mut bits = vec![];
        if let Some(k) = sh["kind"].as_str() {
            bits.push(k.to_string());
        }
        if let Some(k) = sh["state"].as_str() {
            bits.push(k.to_string());
        }
        match (sh["used"].as_str(), sh["rows"].as_u64()) {
            (_, Some(0)) | (None, Some(_)) => bits.push("empty".into()),
            (Some(u), Some(n)) => {
                bits.push(u.to_string());
                bits.push(format!("{n} rows"));
            }
            _ => {}
        }
        for k in ["formulas", "merged", "cond_formats", "validations", "charts", "pivots", "images", "comments"] {
            if let Some(n) = sh[k].as_u64() {
                bits.push(format!("{n} {}", k.replace('_', " ")));
            }
        }
        if !bits.is_empty() {
            s.push_str(&format!(" ({})", bits.join(", ")));
        }
        s.push('\n');
        if let Some(h) = sh.get("header") {
            let cols: Vec<&str> = h["cols"].as_array().into_iter().flatten().filter_map(|c| c.as_str()).collect();
            s.push_str(&format!("  header row {}: {}\n", h["row"], cols.join(" | ")));
        }
        for t in sh["tables"].as_array().into_iter().flatten() {
            let cols: Vec<&str> = t["cols"].as_array().into_iter().flatten().filter_map(|c| c.as_str()).collect();
            let n = t["data_rows"].as_u64().unwrap_or(0);
            let rows = format!(
                "{n} data row{}{}",
                if n == 1 { "" } else { "s" },
                if t["totals_row"] == json!(true) { " + totals row" } else { "" }
            );
            s.push_str(&format!(
                "  table {} {} ({rows}): {}\n",
                t["name"].as_str().unwrap_or(""),
                t["ref"].as_str().unwrap_or(""),
                cols.join(" | ")
            ));
        }
    }
    if let Some(n) = v["sheets_omitted"].as_u64() {
        s.push_str(&format!("- …{n} more sheets\n"));
    }
    if let Some(names) = v["names"].as_array() {
        let list: Vec<String> = names
            .iter()
            .map(|n| {
                let scope = n["scope"].as_str().map(|s| format!(" [{s}]")).unwrap_or_default();
                format!("{}={}{}", n["name"].as_str().unwrap_or(""), n["ref"].as_str().unwrap_or(""), scope)
            })
            .collect();
        s.push_str(&format!("names: {}", list.join(", ")));
        if let Some(n) = v["names_omitted"].as_u64() {
            s.push_str(&format!(", …+{n}"));
        }
        s.push('\n');
    }
    s
}
