//! Hide/show rows and sheets, and row heights (columns: `layout::columns`).

use crate::util::{err, quote_sheet, split_sheet, E, R};
use serde_json::{json, Value};
use xle_core::visibility::RowChange;

/// `Sheet!3:5`, `3:5`, `7`, `Sheet!7`, or a range (`A3:F5`: its rows) -> (sheet, r1, r2).
fn parse_rows(spec: &str, sheet: Option<&str>) -> R<(Option<String>, u32, u32)> {
    let (sh, area) = match split_sheet(spec) {
        Some((s, a)) => (Some(s), a),
        None => (sheet.map(str::to_string), spec.trim().to_string()),
    };
    let area = area.replace('$', "");
    let num = |x: &str| x.trim().parse::<u32>().ok().filter(|n| (1..=1_048_576).contains(n));
    let (a, b) = area.split_once(':').unwrap_or((&area, &area));
    if let (Some(x), Some(y)) = (num(a), num(b)) {
        return Ok((sh, x.min(y), x.max(y)));
    }
    if let Some(r) = xle_core::Range::parse(&area) {
        return Ok((sh, r.first.row, r.last.row));
    }
    err(format!("{spec:?}: expected rows like Sales!3:5, 7, or a range (A3:F5)"))
}

fn sheet_name(wb: &xle_core::Workbook, sheet: Option<&str>) -> R<String> {
    match sheet {
        Some(s) => wb
            .sheet_names()
            .into_iter()
            .find(|x| x.eq_ignore_ascii_case(s))
            .ok_or_else(|| E(format!("no sheet named {s:?}; sheets: {}", wb.sheet_names().join(", ")))),
        None => crate::read::default_sheet(wb),
    }
}

/// Hide/show rows and set (or reset, `height` <= 0) their height.
pub fn rows(
    bytes: &[u8],
    targets: &[String],
    sheet: Option<&str>,
    hidden: Option<bool>,
    height: Option<f64>,
) -> R<(Vec<u8>, Value)> {
    if targets.is_empty() {
        return err("give the rows, e.g. 'Sales!3:5' or 7");
    }
    if hidden.is_none() && height.is_none() {
        return err("give --hide, --unhide or --height N (--height default resets)");
    }
    let mut wb = xle_core::Workbook::open(bytes.to_vec())?;
    let ch = RowChange { hidden, height: height.map(|h| if h < 0.0 { None } else { Some(h) }) };
    let mut done = vec![];
    for t in targets {
        let (sh, r1, r2) = parse_rows(t, sheet)?;
        let s = sheet_name(&wb, sh.as_deref())?;
        let n = wb.set_rows(&s, r1, r2, &ch)?;
        let mut what = vec![];
        match hidden {
            Some(true) => what.push("hidden".to_string()),
            Some(false) => what.push("shown".to_string()),
            None => {}
        }
        match ch.height {
            Some(Some(h)) => what.push(format!("height {h}")),
            Some(None) => what.push("default height".into()),
            None => {}
        }
        let span = if r1 == r2 { r1.to_string() } else { format!("{r1}:{r2}") };
        done.push(if n == 0 {
            format!("{}!{span}: already {}", quote_sheet(&s), what.join(", "))
        } else {
            format!("{}!{span}: {} ({n} row(s) changed)", quote_sheet(&s), what.join(", "))
        });
    }
    let out = wb.save()?;
    Ok((out, json!({"layout": done, "cells_set": 0, "changes": [], "settings_changed": ["rows"]})))
}

/// Show (`visible`), hide (`hidden`) or very-hide (`veryHidden`: only VBA can show it) a sheet.
pub fn sheet_visibility(bytes: &[u8], sheet: &str, state: &str) -> R<(Vec<u8>, Value)> {
    let mut wb = xle_core::Workbook::open(bytes.to_vec())?;
    let s = sheet_name(&wb, Some(sheet))?;
    let before = wb.sheets().iter().find(|x| x.name == s).map(|x| x.state.clone()).unwrap_or_default();
    let active = wb.set_sheet_visibility(&s, state)?;
    let out = wb.save()?;
    let word = |st: &str| match st {
        "hidden" => "hidden",
        "veryHidden" => "very hidden (only VBA or the Excel object model can show it)",
        _ => "visible",
    };
    let mut line = if before == state {
        format!("{} is already {}", quote_sheet(&s), word(state))
    } else {
        format!("{} is now {} (was {})", quote_sheet(&s), word(state), word(&before))
    };
    if let Some(a) = &active {
        line.push_str(&format!("; {} is now the active sheet", quote_sheet(a)));
    }
    Ok((
        out,
        json!({"layout": [line], "cells_set": 0, "changes": [], "settings_changed": ["sheetState", "sheetViews"], "sheet_state": {"sheet": s, "state": state, "was": before}}),
    ))
}
