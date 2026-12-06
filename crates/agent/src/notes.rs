//! Cell notes (Review > New Note): add, replace or delete the note on a cell.

use crate::util::{err, quote_sheet, split_sheet, E, R};
use serde_json::{json, Value};
use xle_core::{CellRef, Workbook};

/// One note to write: `text` None deletes the note.
pub struct NoteSpec {
    pub cell: String,
    pub text: Option<String>,
}

/// Apply notes in order. `author` is shown in Excel's note box and in `features`.
pub fn notes(bytes: &[u8], specs: &[NoteSpec], author: Option<&str>, sheet: Option<&str>) -> R<(Vec<u8>, Value)> {
    if specs.is_empty() {
        return err("no notes given: pass a cell and its text (or remove)");
    }
    let mut wb = Workbook::open(bytes.to_vec())?;
    let author = author.unwrap_or("xle");
    let mut done = vec![];
    for s in specs {
        let (sh, a1) = match split_sheet(&s.cell) {
            Some((sh, a)) => (Some(sh), a),
            None => (sheet.map(str::to_string), s.cell.trim().to_string()),
        };
        let sh = match sh {
            Some(x) => wb
                .sheet_names()
                .into_iter()
                .find(|n| n.eq_ignore_ascii_case(&x))
                .ok_or_else(|| E(format!("{}: no sheet named {x:?}", s.cell)))?,
            None => crate::read::default_sheet(&wb)?,
        };
        let at = CellRef::parse(&a1.replace('$', ""))
            .map_err(|_| E(format!("{:?}: a note goes on one cell, e.g. B2 or Sales!B2", s.cell)))?;
        let label = format!("{}!{}", quote_sheet(&sh), at.to_a1());
        match &s.text {
            Some(t) => {
                if t.trim().is_empty() {
                    return err(format!("{label}: the note text is empty (pass remove to delete a note)"));
                }
                let old = wb.set_note(&sh, at, t, author)?;
                done.push(json!({"cell": label, "note": t, "before": old}));
            }
            None => {
                let old = wb.remove_note(&sh, at)?.ok_or_else(|| E(format!("{label} has no note to remove")))?;
                done.push(json!({"cell": label, "note": null, "before": old}));
            }
        }
    }
    let out = wb.save()?;
    let mut rep =
        json!({"cell_notes": done, "cells_set": 0, "changes": [], "settings_changed": ["legacyDrawing", "notes"]});
    crate::add_notes(&mut rep, wb.take_notes());
    Ok((out, rep))
}

/// Text report for the CLI and MCP.
pub fn report_text(rep: &Value) -> String {
    let mut s = String::new();
    for n in rep["cell_notes"].as_array().into_iter().flatten() {
        let cell = n["cell"].as_str().unwrap_or("");
        let short = |v: &Value| {
            let t = v.as_str().unwrap_or("");
            let t: String = t.chars().take(80).collect();
            format!("{t:?}")
        };
        match (n["note"].is_null(), n["before"].is_null()) {
            (true, _) => s.push_str(&format!("note removed from {cell} (was {})\n", short(&n["before"]))),
            (false, true) => s.push_str(&format!("note added to {cell}: {}\n", short(&n["note"]))),
            (false, false) => {
                s.push_str(&format!("note on {cell} replaced: {} (was {})\n", short(&n["note"]), short(&n["before"])))
            }
        }
    }
    s
}
