//! `xle chart`: a column, bar, line, pie or scatter chart from a range, the
//! way Excel's Insert Chart reads a selection: a text first row names the
//! series, a text (or date) first column holds the categories, every other
//! column is a series.

use crate::util::{err, quote_sheet, E, R};
use serde_json::{json, Value};
use xle_core::charts::{ChartKind, ChartSpec, Series};
use xle_core::{CellRef, CellValue, Range};

#[derive(Debug, Clone, Default)]
pub struct ChartArgs {
    pub kind: String,
    /// The data range, e.g. `Sales!A1:C13`.
    pub data: String,
    pub title: Option<String>,
    /// Top-left cell of the chart (`Sales!E2`); default: right of the data.
    pub at: Option<String>,
    /// Size in columns x rows (`8x15`).
    pub size: Option<String>,
    pub no_legend: bool,
}

impl ChartArgs {
    pub fn from_json(v: &Value) -> R<ChartArgs> {
        Ok(ChartArgs {
            kind: v["type"].as_str().or(v["kind"].as_str()).unwrap_or("column").to_string(),
            data: v["data"]
                .as_str()
                .or(v["target"].as_str())
                .ok_or_else(|| E("chart needs `data` (e.g. Sales!A1:C13)".into()))?
                .to_string(),
            title: v["title"].as_str().map(str::to_string),
            at: v["at"].as_str().map(str::to_string),
            size: v["size"].as_str().map(str::to_string),
            no_legend: v["legend"].as_bool() == Some(false),
        })
    }
}

fn abs(sheet: &str, r: Range) -> String {
    let c = |x: CellRef| format!("${}${}", xle_core::cellref::col_to_letters(x.col), x.row);
    let q = xle_core::sheets::quote_sheet_name(sheet);
    if r.first == r.last {
        format!("{q}!{}", c(r.first))
    } else {
        format!("{q}!{}:{}", c(r.first), c(r.last))
    }
}

fn text_of(v: &CellValue, iso: Option<String>) -> String {
    if let Some(s) = iso {
        return s;
    }
    match v {
        CellValue::String(s) => s.clone(),
        CellValue::Number(n) => crate::util::num(*n).to_string(),
        CellValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        CellValue::Error(e) => e.clone(),
        CellValue::Empty => String::new(),
    }
}

pub fn chart(bytes: &[u8], a: &ChartArgs, sheet: Option<&str>) -> R<(Vec<u8>, Value)> {
    let kind = match a.kind.to_ascii_lowercase().as_str() {
        "column" | "col" | "columns" => ChartKind::Column,
        "bar" | "bars" => ChartKind::Bar,
        "line" | "lines" => ChartKind::Line,
        "pie" => ChartKind::Pie,
        "scatter" | "xy" => ChartKind::Scatter,
        other => return err(format!("chart type {other:?}: use column, bar, line, pie or scatter")),
    };
    let mut d = crate::Doc::open(bytes.to_vec())?;
    let res = crate::read::resolve(&mut d.wb, &d.meta, &a.data, sheet).map_err(|e| E(format!("{}: {e}", a.data)))?;
    let (s, r) = (res.sheet.clone(), res.range);
    let cells = d.wb.cells_in(&s, r)?;
    let get = |row: u32, col: u32| cells.iter().find(|(c, _)| c.row == row && c.col == col).map(|(_, x)| x.clone());
    let is_text = |row: u32, col: u32| matches!(get(row, col).map(|c| c.value), Some(CellValue::String(_)));
    let ncols = r.last.col - r.first.col + 1;
    let nrows = r.last.row - r.first.row + 1;
    // Header row: every cell after the first column is text (or the whole row is).
    let value_cols_start = if ncols > 1 { r.first.col + 1 } else { r.first.col };
    let header = nrows > 1 && (value_cols_start..=r.last.col).all(|c| is_text(r.first.row, c));
    let first_data_row = if header { r.first.row + 1 } else { r.first.row };
    // Category column: the first column, when there is more than one and it is not all numbers
    // (for scatter: the first column holds the x values).
    let first_col_numeric = (first_data_row..=r.last.row)
        .filter_map(|row| get(row, r.first.col))
        .all(|c| matches!(c.value, CellValue::Number(_)) && !d.meta.is_date_style(c.style));
    let has_cats = ncols > 1 && (kind == ChartKind::Scatter || !first_col_numeric);
    if kind == ChartKind::Scatter && ncols < 2 {
        return err("a scatter chart needs an x column and at least one y column");
    }
    if first_data_row > r.last.row {
        return err(format!("{}: no data rows under the header", a.data));
    }
    let data_rows = Range {
        first: CellRef { row: first_data_row, col: r.first.col },
        last: CellRef { row: r.last.row, col: r.first.col },
    };
    let mut spec = ChartSpec {
        kind,
        title: a.title.clone(),
        categories_ref: None,
        categories: vec![],
        x_values: vec![],
        series: vec![],
        from: CellRef { row: 1, col: 1 },
        to: CellRef { row: 1, col: 1 },
        legend: !a.no_legend,
    };
    if has_cats {
        spec.categories_ref = Some(abs(&s, data_rows));
        for row in first_data_row..=r.last.row {
            let c = get(row, r.first.col);
            let iso = c.as_ref().filter(|c| d.meta.is_date_style(c.style)).and_then(|c| match c.value {
                CellValue::Number(n) => crate::util::serial_to_iso(n, d.meta.date1904),
                _ => None,
            });
            spec.categories.push(c.as_ref().map(|c| text_of(&c.value, iso)).unwrap_or_default());
            spec.x_values.push(c.and_then(|c| if let CellValue::Number(n) = c.value { Some(n) } else { None }));
        }
    }
    let first_series_col = if has_cats { r.first.col + 1 } else { r.first.col };
    for col in first_series_col..=r.last.col {
        let vr = Range { first: CellRef { row: first_data_row, col }, last: CellRef { row: r.last.row, col } };
        let values: Vec<Option<f64>> = (first_data_row..=r.last.row)
            .map(|row| get(row, col).and_then(|c| if let CellValue::Number(n) = c.value { Some(n) } else { None }))
            .collect();
        let (name_ref, name) = if header {
            let h = Range { first: CellRef { row: r.first.row, col }, last: CellRef { row: r.first.row, col } };
            (Some(abs(&s, h)), get(r.first.row, col).map(|c| text_of(&c.value, None)))
        } else {
            (None, None)
        };
        spec.series.push(Series { name_ref, name, values_ref: abs(&s, vr), values });
    }
    if kind == ChartKind::Pie && spec.series.len() > 1 {
        spec.series.truncate(1);
    }
    if spec.series.iter().all(|x| x.values.iter().all(Option::is_none)) {
        return err(format!("refused: {}: no numbers to plot (the series columns hold no numeric values)", a.data));
    }
    // Where: default to the right of the data, on the data's sheet.
    let (w, h) = match &a.size {
        Some(sz) => {
            let (x, y) = sz.split_once(['x', 'X']).ok_or_else(|| E("size: COLSxROWS, e.g. 8x15".into()))?;
            (
                x.trim().parse::<u32>().map_err(|_| E("size: COLSxROWS, e.g. 8x15".into()))?,
                y.trim().parse::<u32>().map_err(|_| E("size: COLSxROWS, e.g. 8x15".into()))?,
            )
        }
        None => (8, 15),
    };
    let (target_sheet, from) = match &a.at {
        Some(at) => {
            let (sh, cell) = match crate::util::split_sheet(at) {
                Some((x, c)) => (x, c),
                None => (s.clone(), at.clone()),
            };
            let sh =
                d.wb.sheet_names()
                    .into_iter()
                    .find(|x| x.eq_ignore_ascii_case(&sh))
                    .ok_or_else(|| E(format!("no sheet named {sh:?}")))?;
            (sh, CellRef::parse(&cell.replace('$', "")).map_err(|_| E(format!("at {at:?}: expected a cell like E2")))?)
        }
        None => {
            // Right of everything on the sheet, so the chart covers no cells in use.
            let used = crate::read::used_range(&mut d.wb, &s)?.unwrap_or(r);
            (s.clone(), CellRef { row: r.first.row, col: used.last.col.max(r.last.col) + 2 })
        }
    };
    spec.from = from;
    spec.to = CellRef { row: from.row + h.max(1), col: from.col + w.max(1) };
    let part = d.wb.add_chart(&target_sheet, &spec)?;
    let out = d.wb.save()?;
    let names: Vec<String> =
        spec.series.iter().map(|x| x.name.clone().unwrap_or_else(|| x.values_ref.clone())).collect();
    let line = format!(
        "{} chart{} on {}!{}: {} series ({}){}",
        a.kind.to_ascii_lowercase(),
        a.title.as_ref().map(|t| format!(" {t:?}")).unwrap_or_default(),
        quote_sheet(&target_sheet),
        Range { first: spec.from, last: spec.to }.to_a1(),
        spec.series.len(),
        names.join(", "),
        spec.categories_ref.as_ref().map(|c| format!(", categories {c}")).unwrap_or_default()
    );
    let mut rep =
        json!({"layout": [line], "cells_set": 0, "changes": [], "chart": part, "settings_changed": ["drawing"]});
    if !header {
        crate::add_notes(
            &mut rep,
            vec![
                "the first row holds numbers, so the series have no names (include a header row in DATA to name them)"
                    .into(),
            ],
        );
    }
    let mut notes = vec!["the chart reads the cells, so it follows later edits to them".to_string()];
    if kind == ChartKind::Pie && r.last.col - first_series_col >= 1 {
        notes.push("a pie chart shows one series: the first value column".into());
    }
    crate::add_notes(&mut rep, notes);
    Ok((out, rep))
}
