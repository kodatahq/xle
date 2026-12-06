//! Read-only inspection for agents: formula errors, precedents and dependents,
//! and goal seek (what input gives a target result).

use crate::calc::{precedents, Prec};
use crate::meta::Meta;
use crate::util::{err, quote_sheet, value_json, E, R};
use serde_json::{json, Value};
use xle_core::{CellRef, CellValue, Range, SheetKind, Workbook};

type FCell = (usize, CellRef, String, CellValue);

fn formula_cells(w: &mut Workbook) -> R<Vec<FCell>> {
    let mut v = vec![];
    for (i, s) in w.sheets().to_vec().iter().enumerate() {
        if s.kind != SheetKind::Worksheet {
            continue;
        }
        for (at, c) in w.cells(&s.name)? {
            if let Some(f) = c.formula {
                v.push((i, at, f, c.value));
            }
        }
    }
    Ok(v)
}

fn a1(names: &[String], si: usize, at: CellRef) -> String {
    format!("{}!{}", quote_sheet(&names[si]), at.to_a1())
}

/// Formula cells whose saved result is an error, and formulas that contain
/// `#REF!` (a reference that was deleted).
pub fn errors(bytes: &[u8], max: usize) -> R<Value> {
    let mut w = Workbook::open(bytes.to_vec())?;
    let meta = Meta::load(&mut w)?;
    let names = w.sheet_names();
    let mut out = vec![];
    let mut by_kind = std::collections::BTreeMap::<String, usize>::new();
    let mut total = 0;
    for (si, at, f, v) in formula_cells(&mut w)? {
        let kind = match &v {
            CellValue::Error(e) => Some(e.clone()),
            _ if f.contains("#REF!") => Some("#REF! in formula".into()),
            _ => None,
        };
        if let Some(k) = kind {
            total += 1;
            *by_kind.entry(k.clone()).or_default() += 1;
            if out.len() < max {
                out.push(json!({"cell": a1(&names, si, at), "formula": format!("={f}"), "error": k, "value": value_json(&v, None, &meta)}));
            }
        }
    }
    Ok(json!({"errors": out, "count": total, "by_kind": by_kind,
        "note": "saved results: after editing, run calc for current values"}))
}

pub fn errors_text(v: &Value) -> String {
    let mut s = format!("{} formula error(s)", v["count"]);
    if let Some(o) = v["by_kind"].as_object().filter(|o| !o.is_empty()) {
        s.push_str(&format!(" ({})", o.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ")));
    }
    s.push('\n');
    for e in v["errors"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "  {}: {} → {}\n",
            e["cell"].as_str().unwrap_or(""),
            e["formula"].as_str().unwrap_or(""),
            e["error"].as_str().unwrap_or("")
        ));
    }
    s
}

fn prec_areas(p: &[Prec], names: &[String]) -> (Vec<(usize, Range)>, bool) {
    let mut v = vec![];
    let mut dynamic = false;
    for x in p {
        match x {
            Prec::Area(si, r) => v.push((*si, *r)),
            Prec::Dynamic => dynamic = true,
        }
    }
    let _ = names;
    (v, dynamic)
}

/// Precedents (what a cell reads) or dependents (what reads it), `depth` levels deep.
pub fn trace(bytes: &[u8], target: &str, sheet: Option<&str>, dependents: bool, depth: usize, max: usize) -> R<Value> {
    let mut w = Workbook::open(bytes.to_vec())?;
    let meta = Meta::load(&mut w)?;
    let names = w.sheet_names();
    let res = crate::read::resolve(&mut w, &meta, target, sheet).map_err(|e| E(format!("{target}: {e}")))?;
    let si0 = names.iter().position(|n| *n == res.sheet).unwrap_or(0);
    let cells = formula_cells(&mut w)?;
    let fmap: std::collections::HashMap<(usize, CellRef), &FCell> = cells.iter().map(|c| ((c.0, c.1), c)).collect();
    let mut seen = std::collections::HashSet::new();
    let mut frontier: Vec<(usize, Range)> = vec![(si0, res.range)];
    let mut levels = vec![];
    let mut dyn_note = false;
    let mut count = 0;
    for level in 1..=depth.max(1) {
        let mut items = vec![];
        let mut next = vec![];
        if dependents {
            for c in &cells {
                if seen.contains(&(c.0, c.1)) {
                    continue;
                }
                let (areas, dynamic) = prec_areas(&precedents(&c.2, c.0, &names, &meta, 0), &names);
                let hit = areas.iter().any(|(s, r)| {
                    frontier.iter().any(|(fs, fr)| {
                        s == fs
                            && r.first.row <= fr.last.row
                            && r.last.row >= fr.first.row
                            && r.first.col <= fr.last.col
                            && r.last.col >= fr.first.col
                    })
                });
                dyn_note |= dynamic;
                if hit {
                    seen.insert((c.0, c.1));
                    count += 1;
                    if items.len() < max {
                        items.push(json!({"cell": a1(&names, c.0, c.1), "formula": format!("={}", c.2), "value": value_json(&c.3, None, &meta)}));
                    }
                    next.push((c.0, Range { first: c.1, last: c.1 }));
                }
            }
        } else {
            for (fs, fr) in &frontier {
                for row in fr.first.row..=fr.last.row.min(fr.first.row + 200) {
                    for col in fr.first.col..=fr.last.col.min(fr.first.col + 50) {
                        let Some(c) = fmap.get(&(*fs, CellRef { row, col })) else { continue };
                        if !seen.insert((c.0, c.1)) {
                            continue;
                        }
                        let (areas, dynamic) = prec_areas(&precedents(&c.2, c.0, &names, &meta, 0), &names);
                        dyn_note |= dynamic;
                        for (s, r) in areas {
                            count += 1;
                            if items.len() < max {
                                let vals = w.cells_in(&names[s], r).map(|v| v.len()).unwrap_or(0);
                                items.push(json!({"from": a1(&names, c.0, c.1), "reads": format!("{}!{}", quote_sheet(&names[s]), r.to_a1()), "non_empty_cells": vals}));
                            }
                            next.push((s, r));
                        }
                    }
                }
            }
        }
        if items.is_empty() {
            break;
        }
        levels.push(json!({"level": level, "items": items}));
        frontier = next;
    }
    let mut v = json!({"target": format!("{}!{}", quote_sheet(&res.sheet), res.range.to_a1()), "direction": if dependents { "dependents" } else { "precedents" }, "levels": levels, "count": count});
    if dyn_note {
        v["note"] = json!(
            "some formulas use INDIRECT/OFFSET or external links: their references are only known when calculated"
        );
    }
    Ok(v)
}

pub fn trace_text(v: &Value) -> String {
    let mut s = format!("{} of {}\n", v["direction"].as_str().unwrap_or(""), v["target"].as_str().unwrap_or(""));
    for l in v["levels"].as_array().into_iter().flatten() {
        s.push_str(&format!("level {}:\n", l["level"]));
        for i in l["items"].as_array().into_iter().flatten() {
            if let Some(f) = i["from"].as_str() {
                s.push_str(&format!(
                    "  {f} reads {} ({} non-empty)\n",
                    i["reads"].as_str().unwrap_or(""),
                    i["non_empty_cells"]
                ));
            } else {
                s.push_str(&format!(
                    "  {}: {} → {}\n",
                    i["cell"].as_str().unwrap_or(""),
                    i["formula"].as_str().unwrap_or(""),
                    crate::util::brief_text(&i["value"])
                ));
            }
        }
    }
    if v["levels"].as_array().is_none_or(|l| l.is_empty()) {
        s.push_str("  (none)\n");
    }
    if let Some(n) = v["note"].as_str() {
        s.push_str(&format!("note: {n}\n"));
    }
    s
}

/// Find the value of `changing` (a constant input cell) that makes `set_cell`
/// equal `to`. Nothing is written. The result cell must be one the evaluator
/// computes with confidence (see `calc`).
pub fn goal_seek(bytes: &[u8], set_cell: &str, to: f64, changing: &str, sheet: Option<&str>) -> R<Value> {
    let mut w = Workbook::open(bytes.to_vec())?;
    let meta = Meta::load(&mut w)?;
    let rs = crate::read::resolve(&mut w, &meta, set_cell, sheet).map_err(|e| E(format!("{set_cell}: {e}")))?;
    let rc = crate::read::resolve(&mut w, &meta, changing, sheet).map_err(|e| E(format!("{changing}: {e}")))?;
    if rs.range.first != rs.range.last || rc.range.first != rc.range.last {
        return err("goal seek needs single cells");
    }
    let target = w.get_cell(&rs.sheet, &rs.range.first.to_a1())?;
    if target.formula.is_none() {
        return err(format!("{set_cell} has no formula"));
    }
    let input = w.get_cell(&rc.sheet, &rc.range.first.to_a1())?;
    if input.formula.is_some() {
        return err(format!("{changing} holds a formula; goal seek changes a constant input"));
    }
    let x0 = match input.value {
        CellValue::Number(n) => n,
        CellValue::Empty => 0.0,
        _ => return err(format!("{changing} is not a number")),
    };
    // Trust: the result cell must be verified or computed on the file as is.
    let base = crate::calc::run(bytes, bytes)?;
    let si = base.sheet_names.iter().position(|n| *n == rs.sheet).unwrap_or(0);
    match base.cells.get(&(si, rs.range.first)) {
        Some(o) if o.status == "refused" => {
            return err(format!("{set_cell} cannot be computed reliably: {}", o.reason.clone().unwrap_or_default()))
        }
        _ => {}
    }
    let f = |x: f64| -> R<f64> {
        let edits = [crate::edit::EditSpec {
            target: format!("{}!{}", quote_sheet(&rc.sheet), rc.range.first.to_a1()),
            sheet: None,
            value: json!(x),
            style: None,
        }];
        let after = crate::apply(bytes, &edits, true)?.0;
        let c = crate::calc::run(bytes, &after)?;
        match c.cells.get(&(si, rs.range.first)) {
            Some(o) => match (&o.value, o.status) {
                (Some(CellValue::Number(v)), s) if s != "refused" => Ok(*v),
                (_, "refused") => {
                    err(format!("{set_cell} cannot be computed reliably: {}", o.reason.clone().unwrap_or_default()))
                }
                (v, _) => err(format!("{set_cell} is not a number at {x}: {v:?}")),
            },
            None => err(format!("{set_cell} not found")),
        }
    };
    // Secant method with a bisection fallback once the root is bracketed.
    let (mut a, mut fa) = (x0, f(x0)? - to);
    let mut b = if x0 == 0.0 { 1.0 } else { x0 * 1.1 };
    let mut fb = f(b)? - to;
    let mut it = 2;
    let tol = 1e-9 * to.abs().max(1.0);
    while it < 60 && fb.abs() > tol {
        let mut c = if fb != fa { b - fb * (b - a) / (fb - fa) } else { b * 2.0 + 1.0 };
        if !c.is_finite() {
            c = (a + b) / 2.0;
        }
        let fc = f(c)? - to;
        it += 1;
        a = b;
        fa = fb;
        b = c;
        fb = fc;
    }
    let ok = fb.abs() <= tol.max(1e-7 * to.abs());
    // An input that held a whole number (a quantity, a headcount) usually has to stay whole:
    // the nearest whole values and what they give, next to the exact solution.
    let mut whole = vec![];
    if ok && x0.fract() == 0.0 && b.fract().abs() > 1e-9 && b.abs() < 1e15 {
        for x in [b.floor(), b.ceil()] {
            if let Ok(y) = f(x) {
                whole.push(json!({"value": x, "result": y}));
            }
        }
    }
    Ok(json!({
        "whole_values": whole,
        "set_cell": format!("{}!{}", quote_sheet(&rs.sheet), rs.range.first.to_a1()),
        "to": to,
        "changing": format!("{}!{}", quote_sheet(&rc.sheet), rc.range.first.to_a1()),
        "found": ok,
        "value": b,
        "result": fb + to,
        "start_value": x0,
        "evaluations": it,
        "note": if ok { "nothing written: set the input to this value to apply it" } else { "no solution found near the current value" },
    }))
}

pub fn goal_seek_text(v: &Value) -> String {
    let n = |x: &Value| x.as_f64().map(crate::util::num15).unwrap_or_else(|| x.to_string());
    if v["found"] == json!(true) {
        let mut s = format!(
            "goal seek: {} = {} gives {} = {} (was {}; {} evaluations; nothing written)\n",
            v["changing"].as_str().unwrap_or(""),
            n(&v["value"]),
            v["set_cell"].as_str().unwrap_or(""),
            n(&v["result"]),
            n(&v["start_value"]),
            v["evaluations"]
        );
        let w: Vec<String> = v["whole_values"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| format!("{} gives {}", n(&x["value"]), n(&x["result"])))
            .collect();
        if !w.is_empty() {
            s.push_str(&format!(
                "note: {} held a whole number; nearest whole values: {}\n",
                v["changing"].as_str().unwrap_or(""),
                w.join(", ")
            ));
        }
        s
    } else {
        format!(
            "goal seek: no solution found for {} = {} by changing {} (best {} → {})\n",
            v["set_cell"].as_str().unwrap_or(""),
            v["to"],
            v["changing"].as_str().unwrap_or(""),
            n(&v["value"]),
            n(&v["result"])
        )
    }
}
