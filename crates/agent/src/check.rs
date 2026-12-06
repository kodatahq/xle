//! Model reads and self-checks for agents building or completing financial models.
//!
//! `model`: a map of each sheet: notes (sign, unit and period conventions), the
//! period header, every labelled row with what it holds (inputs, formulas, links
//! to other sheets, or nothing yet), which sheets feed which, the results nothing
//! else reads (the model's outputs), and empty cells that formulas read.
//!
//! `check`: run when a model is done. It lists the audit findings that are new
//! since the original file (signs included, with new formulas evaluated), empty
//! cells that formulas read, and an input-perturbation test like Tickmark's: each
//! input that feeds the cells you wrote is raised 10%, the workbook recomputed, and
//! the report says which results moved and which way. A result that moves with no
//! input is a typed-in number; a cost that raises profit is a sign error.

use crate::calc::{precedents, Key, Prec};
use crate::conventions::{self, Kind};
use crate::meta::Meta;
use crate::util::{quote_sheet, truncate, R};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use xle_core::{Cell, CellRef, CellValue, Range, SheetKind, Workbook};

type Cells = HashMap<CellRef, Cell>;

fn text(c: Option<&Cell>) -> Option<&str> {
    match c.map(|c| &c.value) {
        Some(CellValue::String(s)) if !s.trim().is_empty() => Some(s.as_str()),
        _ => None,
    }
}

fn is_label(t: &str) -> bool {
    t.chars().filter(|c| c.is_alphabetic()).count() >= 3
}

fn has_value(c: Option<&Cell>) -> bool {
    c.is_some_and(|c| c.formula.is_some() || matches!(c.value, CellValue::Number(_) | CellValue::Bool(_)))
}

/// Row label: the nearest text to the left of `col` in the row.
pub(crate) fn label_of(cells: &Cells, row: u32, col: u32) -> Option<String> {
    (1..col)
        .rev()
        .find_map(|c| text(cells.get(&CellRef { row, col: c })).filter(|t| is_label(t)).map(|t| t.trim().to_string()))
}

fn rng(r: u32, c1: u32, c2: u32) -> String {
    Range { first: CellRef { row: r, col: c1 }, last: CellRef { row: r, col: c2 } }.to_a1()
}

/// Runs of consecutive columns, as A1 ranges on one row.
fn runs(row: u32, cols: &[u32]) -> Vec<String> {
    let mut out = vec![];
    let mut i = 0;
    while i < cols.len() {
        let mut j = i;
        while j + 1 < cols.len() && cols[j + 1] == cols[j] + 1 {
            j += 1;
        }
        out.push(if i == j { CellRef { row, col: cols[i] }.to_a1() } else { rng(row, cols[i], cols[j]) });
        i = j + 1;
    }
    out
}

struct Book {
    names: Vec<String>,
    sheets: Vec<Option<Cells>>,
    meta: Meta,
}

fn load(w: &mut Workbook) -> R<Book> {
    let meta = Meta::load(w)?;
    let names = w.sheet_names();
    let mut sheets = vec![];
    for s in w.sheets().to_vec() {
        sheets.push(if s.kind == SheetKind::Worksheet { Some(w.cells(&s.name)?.into_iter().collect()) } else { None });
    }
    Ok(Book { names, sheets, meta })
}

/// Cells of `area` that exist in the sheet (iterates the smaller of the two).
fn cells_in<'a>(cells: &'a Cells, r: &Range) -> Vec<(&'a CellRef, &'a Cell)> {
    let n = (r.last.row.saturating_sub(r.first.row) as u64 + 1) * (r.last.col.saturating_sub(r.first.col) as u64 + 1);
    if n as usize <= cells.len() * 2 {
        let mut v = vec![];
        for row in r.first.row..=r.last.row {
            for col in r.first.col..=r.last.col {
                if let Some((k, c)) = cells.get_key_value(&CellRef { row, col }) {
                    v.push((k, c));
                }
            }
        }
        v
    } else {
        cells.iter().filter(|(k, _)| r.contains(**k)).collect()
    }
}

/// Every area each formula reads, and the set of cells read by any formula.
struct Graph {
    precs: HashMap<(usize, CellRef), Vec<Prec>>,
    read: HashSet<(usize, CellRef)>,
    /// a formula reads something dynamic (INDIRECT/OFFSET): "read by nothing" is unreliable
    dynamic: bool,
}

fn graph(b: &Book) -> Graph {
    let mut precs = HashMap::new();
    let mut read = HashSet::new();
    let mut dynamic = false;
    for (si, s) in b.sheets.iter().enumerate() {
        let Some(s) = s else { continue };
        for (at, c) in s {
            let Some(f) = &c.formula else { continue };
            let ps = precedents(f, si, &b.names, &b.meta, 0);
            for p in &ps {
                match p {
                    Prec::Dynamic => dynamic = true,
                    Prec::Area(sj, r) => {
                        if let Some(Some(t)) = b.sheets.get(*sj) {
                            for (k, _) in cells_in(t, r) {
                                read.insert((*sj, *k));
                            }
                        }
                    }
                }
            }
            precs.insert((si, *at), ps);
        }
    }
    Graph { precs, read, dynamic }
}

// ------------------------------------------------------------------ model map

/// The header row naming periods (years, quarters, months): (row, columns, kind).
fn period_row(cells: &Cells) -> Option<(u32, Vec<u32>, &'static str)> {
    let mut by_row: BTreeMap<u32, Vec<(u32, &'static str)>> = BTreeMap::new();
    for (at, c) in cells {
        let k = match &c.value {
            CellValue::String(t) => conventions::period_kind(t),
            CellValue::Number(n) if c.formula.is_none() && n.fract() == 0.0 && (1990.0..=2100.0).contains(n) => {
                Some("annual")
            }
            _ => None,
        };
        if let Some(k) = k {
            by_row.entry(at.row).or_default().push((at.col, k));
        }
    }
    by_row.into_iter().find(|(_, v)| v.len() >= 3).map(|(r, mut v)| {
        v.sort();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, k) in &v {
            *counts.entry(k).or_default() += 1;
        }
        let kind = counts.into_iter().max_by_key(|(_, n)| *n).map(|(k, _)| k).unwrap_or("annual");
        (r, v.into_iter().map(|(c, _)| c).collect(), kind)
    })
}

fn sheet_map(b: &Book, g: &Graph, si: usize, max_rows: usize) -> Value {
    let cells = b.sheets[si].as_ref().unwrap();
    let name = &b.names[si];
    let mut notes = vec![];
    let mut texts: Vec<(&CellRef, &str)> = cells.iter().filter_map(|(a, c)| text(Some(c)).map(|t| (a, t))).collect();
    texts.sort_by_key(|(a, _)| (a.row, a.col));
    let mut neg_note = None;
    let mut subtracts = vec![];
    for (at, t) in &texts {
        if conventions::is_note(t) && notes.len() < 10 {
            notes.push(json!({"cell": at.to_a1(), "text": truncate(t.trim(), 160)}));
        }
        if neg_note.is_none() && conventions::negative_note(t) {
            neg_note = Some(json!({"cell": at.to_a1(), "text": truncate(t.trim(), 120)}));
        }
        let terms = conventions::subtracted_terms(t);
        if !terms.is_empty() {
            subtracts.push(json!({"cell": at.to_a1(), "label": truncate(t.trim(), 60), "subtracts": terms}));
        }
    }
    let periods = period_row(cells);
    // rows
    let mut rows: BTreeMap<u32, Vec<(&CellRef, &Cell)>> = BTreeMap::new();
    for (at, c) in cells {
        rows.entry(at.row).or_default().push((at, c));
    }
    let filled_row = |r: u32| rows.get(&r).is_some_and(|v| v.iter().any(|(_, c)| has_value(Some(c))));
    let mut out_rows = vec![];
    let mut empty_rows = 0;
    let mut labelled = 0;
    for (&r, v) in &rows {
        let first_val = v.iter().filter(|(_, c)| has_value(Some(c))).map(|(a, _)| a.col).min();
        let label = label_of(cells, r, first_val.unwrap_or(u32::MAX).min(60));
        let Some(label) = label else { continue };
        if conventions::is_note(&label) && first_val.is_none() {
            continue; // listed under notes
        }
        if periods.as_ref().is_some_and(|(pr, _, _)| *pr == r) {
            continue;
        }
        let mut inputs = vec![];
        let mut formulas = vec![];
        let mut links = 0;
        let mut example = None;
        for (at, c) in v {
            match &c.formula {
                Some(f) => {
                    formulas.push(at.col);
                    if f.contains('!') {
                        links += 1;
                    }
                    if example.is_none() {
                        example = Some(format!("{}: ={}", at.to_a1(), truncate(f, 70)));
                    }
                }
                None if matches!(c.value, CellValue::Number(_)) => inputs.push(at.col),
                None => {}
            }
        }
        inputs.sort();
        formulas.sort();
        let mut row = json!({"row": r, "label": truncate(&label, 50)});
        if inputs.is_empty() && formulas.is_empty() {
            // labelled rows with nothing in them: rows still to fill, or section headings
            let _ = filled_row;
            empty_rows += 1;
            row["kind"] = json!("empty");
            if let Some((pr, pcols, _)) = &periods {
                if r > *pr {
                    row["empty"] = json!(runs(r, pcols));
                }
            }
        } else {
            row["kind"] = json!(match (inputs.is_empty(), formulas.is_empty()) {
                (false, true) => "inputs",
                (true, false) if links == formulas.len() => "links",
                (true, false) => "formulas",
                _ => "mixed",
            });
            if !inputs.is_empty() {
                row["inputs"] = json!(runs(r, &inputs));
            }
            if !formulas.is_empty() {
                row["formulas"] = json!(runs(r, &formulas));
                row["example"] = json!(example);
            }
            // period columns this row leaves empty while it fills others
            if let Some((_, pcols, _)) = &periods {
                let filled: HashSet<u32> = inputs.iter().chain(&formulas).copied().collect();
                let lo = filled.iter().min().copied().unwrap_or(0);
                let blank: Vec<u32> = pcols
                    .iter()
                    .copied()
                    .filter(|c| !filled.contains(c) && *c > lo.saturating_sub(3))
                    .filter(|c| {
                        !has_value(cells.get(&CellRef { row: r, col: *c }))
                            && (has_value(cells.get(&CellRef { row: r - 1, col: *c }))
                                || has_value(cells.get(&CellRef { row: r + 1, col: *c })))
                    })
                    .collect();
                if !blank.is_empty() {
                    row["blank"] = json!(runs(r, &blank));
                }
            }
        }
        labelled += 1;
        if out_rows.len() < max_rows {
            out_rows.push(row);
        }
    }
    // links between sheets
    let mut reads_from: BTreeMap<String, usize> = BTreeMap::new();
    let mut read_by: BTreeMap<String, usize> = BTreeMap::new();
    for ((sj, _), ps) in &g.precs {
        for p in ps {
            if let Prec::Area(sk, _) = p {
                if *sj == si && *sk != si {
                    *reads_from.entry(b.names[*sk].clone()).or_default() += 1;
                } else if *sk == si && *sj != si {
                    *read_by.entry(b.names[*sj].clone()).or_default() += 1;
                }
            }
        }
    }
    // outputs: formulas nothing reads, by row
    let mut outputs: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    if !g.dynamic {
        for (at, c) in cells {
            if c.formula.is_some()
                && !g.read.contains(&(si, *at))
                && matches!(c.value, CellValue::Number(_) | CellValue::Empty)
            {
                outputs.entry(at.row).or_default().push(at.col);
            }
        }
    }
    let outputs: Vec<Value> = outputs
        .into_iter()
        .take(15)
        .map(|(r, mut cols)| {
            cols.sort();
            json!({"cells": runs(r, &cols).join(", "), "label": label_of(cells, r, cols[0]).map(|l| truncate(&l, 50))})
        })
        .collect();
    // empty cells that formulas read (single cells in labelled rows)
    let mut empty_read = vec![];
    let mut seen = HashSet::new();
    for ((sj, at), ps) in &g.precs {
        for p in ps {
            let Prec::Area(sk, r) = p else { continue };
            if *sk != si || r.first != r.last || !seen.insert(r.first) {
                continue;
            }
            let c = cells.get(&r.first);
            let empty = c.is_none_or(|c| c.formula.is_none() && matches!(c.value, CellValue::Empty));
            if empty && label_of(cells, r.first.row, r.first.col).is_some() && empty_read.len() < 15 {
                empty_read.push(json!({
                    "cell": r.first.to_a1(),
                    "read_by": format!("{}!{}", quote_sheet(&b.names[*sj]), at.to_a1()),
                }));
            }
        }
    }
    let used = {
        let (mut r1, mut c1, mut r2, mut c2) = (u32::MAX, u32::MAX, 0, 0);
        for at in cells.keys() {
            r1 = r1.min(at.row);
            c1 = c1.min(at.col);
            r2 = r2.max(at.row);
            c2 = c2.max(at.col);
        }
        if r2 == 0 {
            String::new()
        } else {
            Range { first: CellRef { row: r1, col: c1 }, last: CellRef { row: r2, col: c2 } }.to_a1()
        }
    };
    let mut v = json!({
        "sheet": name,
        "used": used,
        "notes": notes,
        "rows": out_rows,
        "rows_total": labelled,
        "empty_rows": empty_rows,
        "reads_from": reads_from,
        "read_by": read_by,
        "outputs": outputs,
        "empty_cells_read": empty_read,
    });
    if let Some((r, cols, kind)) = periods {
        let first = cells.get(&CellRef { row: r, col: cols[0] }).map(|c| crate::util::brief_text(&cell_json(c)));
        let last =
            cells.get(&CellRef { row: r, col: *cols.last().unwrap() }).map(|c| crate::util::brief_text(&cell_json(c)));
        v["periods"] =
            json!({"row": r, "columns": runs(r, &cols).join(", "), "kind": kind, "first": first, "last": last});
    }
    if neg_note.is_some() || !subtracts.is_empty() {
        v["signs"] = json!({"negative_note": neg_note, "labels_that_subtract": subtracts});
    }
    v
}

fn cell_json(c: &Cell) -> Value {
    match &c.value {
        CellValue::Number(n) => crate::util::num(*n),
        CellValue::String(s) => json!(s),
        CellValue::Bool(b) => json!(b),
        CellValue::Error(e) => json!(e),
        CellValue::Empty => Value::Null,
    }
}

/// `xle model`: the model map of one sheet or every worksheet.
pub fn model(bytes: &[u8], sheet: Option<&str>, max_rows: usize) -> R<Value> {
    let mut w = Workbook::open(bytes.to_vec())?;
    let b = load(&mut w)?;
    let g = graph(&b);
    let mut sheets = vec![];
    for si in 0..b.names.len() {
        if b.sheets[si].is_none() || sheet.is_some_and(|s| !s.eq_ignore_ascii_case(&b.names[si])) {
            continue;
        }
        sheets.push(sheet_map(&b, &g, si, max_rows));
    }
    if sheets.is_empty() {
        if let Some(s) = sheet {
            return crate::util::err(format!("no worksheet named {s:?}; sheets: {}", b.names.join(", ")));
        }
    }
    Ok(json!({"sheets": sheets}))
}

pub fn model_text(v: &Value) -> String {
    let mut s = String::new();
    for sh in v["sheets"].as_array().into_iter().flatten() {
        s.push_str(&format!("== {} ({})", sh["sheet"].as_str().unwrap_or(""), sh["used"].as_str().unwrap_or("")));
        if let Some(p) = sh.get("periods") {
            s.push_str(&format!(
                " periods: row {} {} {} ({} … {})",
                p["row"],
                p["columns"].as_str().unwrap_or(""),
                p["kind"].as_str().unwrap_or(""),
                p["first"].as_str().unwrap_or(""),
                p["last"].as_str().unwrap_or("")
            ));
        }
        s.push('\n');
        let notes = sh["notes"].as_array().cloned().unwrap_or_default();
        if !notes.is_empty() {
            s.push_str("notes (follow their sign, unit and period conventions):\n");
            for n in &notes {
                s.push_str(&format!("  {}: {}\n", n["cell"].as_str().unwrap_or(""), n["text"].as_str().unwrap_or("")));
            }
        }
        if let Some(sg) = sh.get("signs") {
            if let Some(n) = sg["negative_note"].as_object() {
                s.push_str(&format!(
                    "signs: {} asks for deductions as negative numbers; rows that are deductions (Less:, depreciation, repayments, losses, DTL, tax charges) should come out negative and be added\n",
                    n["cell"].as_str().unwrap_or("")
                ));
            }
            for l in sg["labels_that_subtract"].as_array().into_iter().flatten() {
                s.push_str(&format!(
                    "signs: {} {:?} subtracts {}: keep that term positive and subtract it\n",
                    l["cell"].as_str().unwrap_or(""),
                    l["label"].as_str().unwrap_or(""),
                    l["subtracts"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
                        .unwrap_or_default()
                ));
            }
        }
        s.push_str("rows (row label: what it holds):\n");
        for r in sh["rows"].as_array().into_iter().flatten() {
            let mut line = format!(
                "  {:>4} {}: {}",
                r["row"],
                r["label"].as_str().unwrap_or(""),
                r["kind"].as_str().unwrap_or("")
            );
            let list =
                |k: &str| r[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(","));
            if let Some(x) = list("inputs") {
                line.push_str(&format!(" {x}"));
            }
            if let Some(x) = list("formulas") {
                line.push_str(&format!(" {x}"));
            }
            if let Some(e) = r["example"].as_str() {
                line.push_str(&format!(" ({e})"));
            }
            if let Some(x) = list("empty") {
                line.push_str(&format!(" {x}"));
            }
            if let Some(x) = list("blank") {
                line.push_str(&format!("; blank {x}"));
            }
            s.push_str(&line);
            s.push('\n');
        }
        let shown = sh["rows"].as_array().map_or(0, Vec::len);
        if let Some(t) = sh["rows_total"].as_u64().filter(|t| *t as usize > shown) {
            s.push_str(&format!("  … {shown} of {t} labelled rows shown (--max-rows N, or read a range)\n"));
        }
        let obj = |k: &str| {
            sh[k].as_object().map(|m| m.iter().map(|(k, v)| format!("{k} ({v})")).collect::<Vec<_>>().join(", "))
        };
        if let Some(x) = obj("reads_from").filter(|x| !x.is_empty()) {
            s.push_str(&format!("reads from: {x}\n"));
        }
        if let Some(x) = obj("read_by").filter(|x| !x.is_empty()) {
            s.push_str(&format!("read by: {x}\n"));
        }
        let outs = sh["outputs"].as_array().cloned().unwrap_or_default();
        if !outs.is_empty() {
            s.push_str("outputs (formulas no other formula reads): ");
            s.push_str(
                &outs
                    .iter()
                    .map(|o| {
                        format!(
                            "{} {}",
                            o["cells"].as_str().unwrap_or(""),
                            o["label"].as_str().map(|l| format!("{l:?}")).unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; "),
            );
            s.push('\n');
        }
        let er = sh["empty_cells_read"].as_array().cloned().unwrap_or_default();
        if !er.is_empty() {
            s.push_str("empty cells that formulas read: ");
            s.push_str(
                &er.iter()
                    .map(|o| {
                        format!("{} (by {})", o["cell"].as_str().unwrap_or(""), o["read_by"].as_str().unwrap_or(""))
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            s.push('\n');
        }
    }
    s
}

// ------------------------------------------------------------------ check

/// Cells whose value or formula differs between two books (by sheet name).
fn changed_formulas(before: &Book, after: &Book) -> Vec<(usize, CellRef)> {
    let mut out = vec![];
    for (si, s) in after.sheets.iter().enumerate() {
        let Some(s) = s else { continue };
        let old = before
            .names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(&after.names[si]))
            .and_then(|i| before.sheets[i].as_ref());
        for (at, c) in s {
            if c.formula.is_none() {
                continue;
            }
            let prev = old.and_then(|o| o.get(at));
            if prev.is_none_or(|p| p.formula != c.formula) {
                out.push((si, *at));
            }
        }
    }
    out.sort();
    out
}

/// Constant numeric inputs upstream of `targets`, nearest first.
fn upstream_inputs(b: &Book, g: &Graph, targets: &[(usize, CellRef)], cap: usize) -> Vec<(usize, CellRef, f64)> {
    let mut seen: HashSet<(usize, CellRef)> = targets.iter().copied().collect();
    let mut q: VecDeque<(usize, CellRef)> = targets.iter().copied().collect();
    let mut out = vec![];
    while let Some(k) = q.pop_front() {
        let Some(ps) = g.precs.get(&k) else { continue };
        for p in ps {
            let Prec::Area(sj, r) = p else { continue };
            let Some(Some(t)) = b.sheets.get(*sj) else { continue };
            let mut v = cells_in(t, r);
            v.sort_by_key(|(a, _)| (a.row, a.col));
            for (at, c) in v {
                if !seen.insert((*sj, *at)) {
                    continue;
                }
                match (&c.formula, &c.value) {
                    (Some(_), _) => q.push_back((*sj, *at)),
                    (None, CellValue::Number(n)) if out.len() < cap => out.push((*sj, *at, *n)),
                    _ => {}
                }
            }
        }
    }
    out
}

/// Where a cell sits in record-style data: an Excel table's data rows, or a sheet laid out as
/// a header row of field names over rows of records.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    /// Table name, or the quoted sheet name for a plain sheet of records.
    group: String,
    column: String,
    row: u32,
}

/// Tables and record-style sheets of a book, to name cells by column header instead of by the
/// text to their left (which in a list of records is just another field, like a product name).
struct Frame {
    /// (sheet index, table name, data rows and columns, column names)
    tables: Vec<(usize, String, Range, Vec<String>)>,
    /// sheet index -> (header row, column -> header text)
    records: HashMap<usize, (u32, HashMap<u32, String>)>,
}

impl Frame {
    fn new(b: &Book) -> Frame {
        let mut tables = vec![];
        for t in &b.meta.tables {
            let Some(si) = b.names.iter().position(|n| n.eq_ignore_ascii_case(&t.sheet)) else { continue };
            let Some(d) = t.data_range() else { continue };
            tables.push((si, t.name.clone(), d, t.columns.clone()));
        }
        let mut records = HashMap::new();
        for (si, cells) in b.sheets.iter().enumerate() {
            let Some(cells) = cells else { continue };
            if period_row(cells).is_some() || tables.iter().any(|t| t.0 == si) {
                continue;
            }
            // The first row with 3+ text labels and nothing else, over 3+ rows that fill 2+ of
            // those columns each: a list of records (a model keyed by row labels is left alone).
            let mut by_row: BTreeMap<u32, Vec<(u32, &Cell)>> = BTreeMap::new();
            for (at, c) in cells {
                by_row.entry(at.row).or_default().push((at.col, c));
            }
            let Some((&hr, hcells)) =
                by_row.iter().find(|(_, v)| v.iter().any(|(_, c)| has_value(Some(c)) || text(Some(c)).is_some()))
            else {
                continue;
            };
            let heads: HashMap<u32, String> = hcells
                .iter()
                .filter_map(|(col, c)| text(Some(c)).filter(|t| is_label(t)).map(|t| (*col, t.trim().to_string())))
                .collect();
            if heads.len() < 3 || hcells.iter().any(|(_, c)| has_value(Some(c))) {
                continue;
            }
            let full = by_row
                .range(hr + 1..)
                .filter(|(_, v)| {
                    v.iter()
                        .filter(|(col, c)| heads.contains_key(col) && (has_value(Some(c)) || text(Some(c)).is_some()))
                        .count()
                        >= 2
                })
                .count();
            // Periods down the first column (2027, 2028… or Q1, Q2…): a time-series model, read
            // by row as before.
            let first_col = heads.keys().min().copied().unwrap_or(1);
            let periods = by_row
                .range(hr + 1..)
                .filter(|(_, v)| {
                    v.iter().any(|(col, c)| {
                        *col == first_col
                            && match &c.value {
                                CellValue::String(t) => conventions::period_kind(t).is_some(),
                                CellValue::Number(n) => n.fract() == 0.0 && (1990.0..=2100.0).contains(n),
                                _ => false,
                            }
                    })
                })
                .count();
            if full >= 3 && periods < 3 {
                records.insert(si, (hr, heads));
            }
        }
        Frame { tables, records }
    }

    fn place(&self, b: &Book, si: usize, at: CellRef) -> Option<Place> {
        for (tsi, name, d, cols) in &self.tables {
            if *tsi == si && d.contains(at) {
                let column = cols.get((at.col - d.first.col) as usize)?.clone();
                return Some(Place { group: name.clone(), column, row: at.row });
            }
        }
        let (hr, heads) = self.records.get(&si)?;
        if at.row <= *hr {
            return None;
        }
        Some(Place { group: quote_sheet(&b.names[si]), column: heads.get(&at.col)?.clone(), row: at.row })
    }
}

fn label_any(b: &Book, si: usize, at: CellRef) -> String {
    b.sheets[si].as_ref().and_then(|c| label_of(c, at.row, at.col)).unwrap_or_default()
}

/// An input as a reader names it: its table column (`Orders[Quantity]`, or just `Quantity`
/// next to a result in the same table), else its row label, else its address.
fn input_name(b: &Book, f: &Frame, si: usize, at: CellRef, out: Option<&Place>) -> String {
    if let Some(p) = f.place(b, si, at) {
        if out.is_some_and(|o| o.group == p.group) {
            return p.column;
        }
        return if p.group.starts_with('\'') || !f.tables.iter().any(|t| t.1 == p.group) {
            format!("{} {}", p.group, p.column)
        } else {
            format!("{}[{}]", p.group, p.column)
        };
    }
    let il = label_any(b, si, at);
    if il.is_empty() {
        format!("{}!{}", quote_sheet(&b.names[si]), at.to_a1())
    } else {
        il
    }
}

/// `moved_by` without the magnitudes, to compare which inputs move two results and which way.
fn strip_pct(v: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = v
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| (d["input"].as_str().unwrap_or("").to_string(), d["direction"].as_str().unwrap_or("").to_string()))
        .collect();
    out.sort();
    out
}

/// `xle check`: findings new since `since`, empty cells formulas read, and the
/// input-perturbation test on the formulas written since `since` (or on the
/// model's outputs).
pub fn check(bytes: &[u8], since: Option<&[u8]>, sheet: Option<&str>, max: usize) -> R<Value> {
    let mut w = Workbook::open(bytes.to_vec())?;
    let b = load(&mut w)?;
    let g = graph(&b);
    // 1. audit findings (new since the original, with new formulas evaluated)
    let audit = crate::audit::audit(bytes, sheet, None, since, max, false)?;
    // 2. which formulas to test
    let targets: Vec<(usize, CellRef)> = match since {
        Some(prev) => {
            let mut wp = Workbook::open(prev.to_vec())?;
            let bp = load(&mut wp)?;
            changed_formulas(&bp, &b)
        }
        None => {
            let mut v = vec![];
            if !g.dynamic {
                for (si, s) in b.sheets.iter().enumerate() {
                    let Some(s) = s else { continue };
                    for (at, c) in s {
                        if c.formula.is_some() && !g.read.contains(&(si, *at)) {
                            v.push((si, *at));
                        }
                    }
                }
            }
            v.sort();
            v
        }
    };
    let targets: Vec<(usize, CellRef)> = targets
        .into_iter()
        .filter(|(si, _)| sheet.is_none_or(|s| b.names[*si].eq_ignore_ascii_case(s)))
        .take(400)
        .collect();
    let inputs = upstream_inputs(&b, &g, &targets, 60);
    let frame = Frame::new(&b);
    let mut sens = json!(null);
    let mut not_moving = vec![];
    let mut warnings = vec![];
    let mut by_row_out: Vec<Value> = vec![];
    if !targets.is_empty() && !inputs.is_empty() {
        let watch: Vec<Key> = targets.iter().map(|(si, at)| (b.names[*si].clone(), at.row, at.col)).collect();
        let ins: Vec<(Key, f64, f64)> = inputs
            .iter()
            .map(|(si, at, v)| ((b.names[*si].clone(), at.row, at.col), *v, if *v == 0.0 { 1.0 } else { v * 1.1 }))
            .collect();
        match crate::calc::sensitivity(bytes, ins, watch, std::time::Duration::from_secs(25)) {
            Ok(s) => {
                // cached values the engine does not reproduce: leave those cells out
                let trusted: Vec<bool> = targets
                    .iter()
                    .zip(&s.base)
                    .map(|((si, at), v)| {
                        let cached = &b.sheets[*si].as_ref().unwrap()[at].value;
                        let ok_num = matches!(v, CellValue::Number(_));
                        ok_num
                            && match (cached, v) {
                                (CellValue::Number(a), CellValue::Number(x)) => {
                                    (a - x).abs() <= 1e-6 * a.abs().max(1.0)
                                }
                                (CellValue::Empty, _) => true,
                                _ => false,
                            }
                    })
                    .collect();
                // moved[t] = [(input idx, relative change)]
                let mut moved: Vec<Vec<(usize, f64)>> = vec![vec![]; targets.len()];
                for (ii, run) in s.runs.iter().enumerate() {
                    let Some(run) = run else { continue };
                    for (t, (a, x)) in s.base.iter().zip(run).enumerate() {
                        if let (CellValue::Number(a), CellValue::Number(x)) = (a, x) {
                            let d = x - a;
                            if d.abs() > 1e-9 * a.abs().max(1.0) {
                                moved[t].push((ii, if *a == 0.0 { d.signum() } else { d / a.abs() }));
                            }
                        }
                    }
                }
                let ran = s.runs.iter().filter(|r| r.is_some()).count();
                let tested: HashSet<(usize, CellRef)> = inputs
                    .iter()
                    .zip(&s.runs)
                    .filter(|(_, r)| r.is_some())
                    .map(|((si, at, _), _)| (*si, *at))
                    .collect();
                // group by (sheet, row) for the report
                // Model rows are grouped by row; cells in tables or record lists one by one
                // (column by column), then runs of rows that move alike are merged below.
                let mut rows: BTreeMap<(usize, u32, u32, u32), Vec<usize>> = BTreeMap::new();
                for (t, (si, at)) in targets.iter().enumerate() {
                    if trusted[t] {
                        let key = match frame.place(&b, *si, *at) {
                            Some(_) => (*si, at.col, at.row, 1),
                            None => (*si, 0, at.row, 0),
                        };
                        rows.entry(key).or_default().push(t);
                    }
                }
                for ((si, _, r, _), ts) in &rows {
                    let cols: Vec<u32> = ts.iter().map(|t| targets[*t].1.col).collect();
                    let place = frame.place(&b, *si, CellRef { row: *r, col: cols[0] });
                    let label = match &place {
                        Some(p) => format!("{} row {}: {}", p.group, p.row, p.column),
                        None => label_any(&b, *si, CellRef { row: *r, col: cols[0] }),
                    };
                    let cells = format!("{}!{}", quote_sheet(&b.names[*si]), runs(*r, &cols).join(","));
                    let still: Vec<usize> = ts.iter().copied().filter(|t| moved[*t].is_empty()).collect();
                    // integrity checks (balance checks, differences) are meant to stay put
                    let check_row = {
                        let l = label.to_lowercase();
                        ["check", "difference", "variance", "error", "diff"].iter().any(|w| l.contains(w))
                    };
                    if !still.is_empty() && !check_row {
                        let own = upstream_inputs(&b, &g, &still.iter().map(|t| targets[*t]).collect::<Vec<_>>(), 400);
                        // "inputs change but it does not" only when one of its own inputs was tested
                        let own_tested = own.iter().any(|(si2, at2, _)| tested.contains(&(*si2, *at2)));
                        if own.is_empty() || own_tested {
                            let still_cols: Vec<u32> = still.iter().map(|t| targets[*t].1.col).collect();
                            not_moving.push(json!({
                                "cells": format!("{}!{}", quote_sheet(&b.names[*si]), runs(*r, &still_cols).join(",")),
                                "label": label,
                                "why": if own.is_empty() { "it reads no input: a typed-in or constant result" } else { "its inputs change but it does not" },
                            }));
                        }
                    }
                    // inputs (by input row label) that move this row, with direction
                    let mut by_input: BTreeMap<String, (i32, i32, f64)> = BTreeMap::new();
                    for t in ts {
                        for (ii, rel) in &moved[*t] {
                            let (isi, iat, _) = inputs[*ii];
                            let key = input_name(&b, &frame, isi, iat, place.as_ref());
                            let e = by_input.entry(key).or_insert((0, 0, 0.0));
                            if *rel > 0.0 {
                                e.0 += 1;
                            } else {
                                e.1 += 1;
                            }
                            e.2 = e.2.max(rel.abs());
                        }
                    }
                    let mut drivers: Vec<(String, (i32, i32, f64))> = by_input.into_iter().collect();
                    // Largest effect first (to 0.1%), ties by name, so equal rows read alike.
                    let pm = |x: f64| (x * 1000.0).round() as i64;
                    drivers.sort_by(|a, b2| pm(b2.1 .2).cmp(&pm(a.1 .2)).then_with(|| a.0.cmp(&b2.0)));
                    let out_kind = conventions::kind(place.as_ref().map(|p| p.column.as_str()).unwrap_or(&label));
                    let mut ds = vec![];
                    for (il, (up, down, mag)) in drivers.iter().take(8) {
                        let dir = match (up, down) {
                            (u, 0) if *u > 0 => "+",
                            (0, d) if *d > 0 => "-",
                            _ => "±",
                        };
                        ds.push(json!({"input": truncate(il, 40), "direction": dir, "max_change_pct": (mag * 1000.0).round() / 10.0}));
                        let in_kind = conventions::kind(il);
                        let wrong = out_kind == Kind::Profit
                            && ((in_kind == Kind::Cost && dir == "+") || (in_kind == Kind::Revenue && dir == "-"));
                        if wrong && warnings.len() < 10 {
                            warnings.push(json!(format!(
                                "{cells} {:?} {} when {:?} rises: check the signs",
                                truncate(&label, 40),
                                if dir == "+" { "rises" } else { "falls" },
                                truncate(il, 40)
                            )));
                        }
                    }
                    // A run of rows of one table column that move with the same inputs: one line.
                    if let (Some(p), Some(last)) = (&place, by_row_out.last_mut()) {
                        let same = last["group"] == json!(p.group)
                            && last["column"] == json!(p.column)
                            && last["sheet"] == json!(si)
                            && last["last_row"].as_u64() == Some(p.row as u64 - 1)
                            && strip_pct(&last["moved_by"]) == strip_pct(&json!(ds));
                        if same {
                            let first = last["first_row"].as_u64().unwrap_or(0) as u32;
                            let col = cols[0];
                            last["last_row"] = json!(p.row);
                            last["cells"] = json!(format!(
                                "{}!{}",
                                quote_sheet(&b.names[*si]),
                                Range { first: CellRef { row: first, col }, last: CellRef { row: p.row, col } }.to_a1()
                            ));
                            last["label"] =
                                json!(format!("{} rows {first}-{}: {}", p.group, p.row, truncate(&p.column, 40)));
                            continue;
                        }
                    }
                    if by_row_out.len() < max {
                        let mut o = json!({"cells": cells, "label": truncate(&label, 60), "moved_by": ds});
                        if let Some(p) = &place {
                            o["group"] = json!(p.group);
                            o["column"] = json!(p.column);
                            o["sheet"] = json!(si);
                            o["first_row"] = json!(p.row);
                            o["last_row"] = json!(p.row);
                        }
                        by_row_out.push(o);
                    }
                }
                // Inputs as a reader names them: a table column counts once, with its cell count.
                // Only inputs that moved a result: a structured reference reads its whole table, so
                // cells of other columns (an order number, a date) are tried but move nothing.
                let moving: HashSet<usize> = moved.iter().flatten().map(|(ii, _)| *ii).collect();
                let mut groups: Vec<(String, usize)> = vec![];
                for (ii, ((si, at, _), r)) in inputs.iter().zip(&s.runs).enumerate() {
                    if r.is_none() || !moving.contains(&ii) {
                        continue;
                    }
                    let n = input_name(&b, &frame, *si, *at, None);
                    match groups.iter_mut().find(|g| g.0 == n) {
                        Some(g) => g.1 += 1,
                        None => groups.push((n, 1)),
                    }
                }
                sens = json!({
                    "inputs": groups.iter().map(|(n, c)| json!({"input": n, "cells": c})).collect::<Vec<_>>(),
                    "inputs_moving": moving.len(),
                    "inputs_tested": ran,
                    "inputs_found": inputs.len(),
                    "results_tested": trusted.iter().filter(|x| **x).count(),
                    "results_left_out": trusted.iter().filter(|x| !**x).count(),
                    "stopped_for_time": s.timed_out,
                });
            }
            Err(e) => sens = json!({"error": e.0}),
        }
    }
    // inputs no formula reads, on the sheets the formulas were written to
    let mut unused = vec![];
    if since.is_some() && !g.dynamic {
        let sheets: HashSet<usize> = targets.iter().map(|(si, _)| *si).collect();
        let mut by_row: BTreeMap<(usize, u32), Vec<u32>> = BTreeMap::new();
        let mut any_read: HashSet<(usize, u32)> = HashSet::new();
        for si in &sheets {
            let Some(cells) = &b.sheets[*si] else { continue };
            for (at, c) in cells {
                if c.formula.is_none() && matches!(c.value, CellValue::Number(_)) {
                    if g.read.contains(&(*si, *at)) {
                        any_read.insert((*si, at.row));
                    } else {
                        by_row.entry((*si, at.row)).or_default().push(at.col);
                    }
                }
            }
        }
        for ((si, r), mut cols) in by_row {
            if any_read.contains(&(si, r)) || unused.len() >= 12 {
                continue;
            }
            cols.sort();
            let label = label_any(&b, si, CellRef { row: r, col: cols[0] });
            if label.is_empty() {
                continue;
            }
            unused.push(json!({"cells": format!("{}!{}", quote_sheet(&b.names[si]), runs(r, &cols).join(",")), "label": truncate(&label, 50)}));
        }
    }
    for o in &mut by_row_out {
        if let Some(m) = o.as_object_mut() {
            for k in ["group", "column", "sheet", "first_row", "last_row"] {
                m.remove(k);
            }
        }
    }
    Ok(json!({
        "scope": if since.is_some() { "formulas written since the original file" } else { "the model's outputs" },
        "audit": audit,
        "sensitivity": sens,
        "results": by_row_out,
        "not_moving": not_moving,
        "direction_warnings": warnings,
        "unused_inputs": unused,
    }))
}

pub fn check_text(v: &Value) -> String {
    let mut s = String::new();
    let a = &v["audit"];
    let n = a["count"].as_u64().unwrap_or(0);
    s.push_str(&format!("check of {}\n", v["scope"].as_str().unwrap_or("")));
    if n == 0 {
        s.push_str("audit: no findings\n");
    } else {
        s.push_str(&crate::audit::audit_text(a));
    }
    let sens = &v["sensitivity"];
    if let Some(e) = sens["error"].as_str() {
        s.push_str(&format!("input test: not run ({e})\n"));
    } else if sens.is_null() {
        s.push_str("input test: no formulas with numeric inputs to test\n");
    } else {
        let groups: Vec<String> = sens["inputs"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|g| {
                let n = g["input"].as_str().unwrap_or("");
                match g["cells"].as_u64().unwrap_or(1) {
                    1 => n.to_string(),
                    c => format!("{n} ({c} cells)"),
                }
            })
            .collect();
        let shown = if groups.len() > 8 {
            format!("{}, …{} more", groups[..8].join(", "), groups.len() - 8)
        } else {
            groups.join(", ")
        };
        let cells = sens["inputs_moving"].as_u64().unwrap_or(0);
        let tried = sens["inputs_tested"].as_u64().unwrap_or(0);
        let mut what = if groups.len() as u64 == cells {
            format!("{} input(s) move the results", groups.len())
        } else {
            format!("{} input(s) in {cells} cell(s) move the results", groups.len())
        };
        if tried > cells {
            what.push_str(&format!(" ({} other cell(s) read moved nothing)", tried - cells));
        }
        s.push_str(&format!(
            "input test: each input cell raised 10% in turn (an input of 0 is set to 1); {what}{}; {} result cell(s) recomputed{}{}\n",
            if shown.is_empty() { String::new() } else { format!(": {shown}") },
            sens["results_tested"],
            if sens["results_left_out"].as_u64().unwrap_or(0) > 0 {
                format!(" ({} left out: the evaluator does not reproduce their saved values)", sens["results_left_out"])
            } else {
                String::new()
            },
            if sens["stopped_for_time"].as_bool() == Some(true) { "; stopped early for time" } else { "" }
        ));
        for r in v["results"].as_array().into_iter().flatten() {
            let ds: Vec<String> = r["moved_by"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|d| format!("{} ({})", d["input"].as_str().unwrap_or(""), d["direction"].as_str().unwrap_or("")))
                .collect();
            let label = r["label"].as_str().unwrap_or("");
            s.push_str(&format!(
                "  {}{} ← {}\n",
                r["cells"].as_str().unwrap_or(""),
                if label.is_empty() { String::new() } else { format!(" {label:?}") },
                if ds.is_empty() { "nothing".to_string() } else { ds.join(", ") }
            ));
        }
        for m in v["not_moving"].as_array().into_iter().flatten() {
            s.push_str(&format!(
                "  DOES NOT MOVE: {} {:?}: {}\n",
                m["cells"].as_str().unwrap_or(""),
                m["label"].as_str().unwrap_or(""),
                m["why"].as_str().unwrap_or("")
            ));
        }
        for w in v["direction_warnings"].as_array().into_iter().flatten() {
            s.push_str(&format!("  DIRECTION: {}\n", w.as_str().unwrap_or("")));
        }
        s.push_str("  Read each line: does the result move with the inputs it should, and the right way?\n");
    }
    let un = v["unused_inputs"].as_array().cloned().unwrap_or_default();
    if !un.is_empty() {
        s.push_str("inputs no formula reads (on the sheets you wrote to; fine if the task does not need them): ");
        s.push_str(
            &un.iter()
                .map(|u| format!("{} {:?}", u["cells"].as_str().unwrap_or(""), u["label"].as_str().unwrap_or("")))
                .collect::<Vec<_>>()
                .join("; "),
        );
        s.push('\n');
    }
    s
}
