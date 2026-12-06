//! Insert > Link: hyperlinks on cells, to a web or mail address or a place in the workbook.

use crate::util::{err, quote_sheet, split_sheet, E, R};
use serde_json::{json, Value};
use xle_core::hyperlinks::LinkTarget;
use xle_core::{CellRef, CellValue};

/// One link to write. `target` None removes the link on the cell.
pub struct LinkSpec {
    pub cell: String,
    pub target: Option<String>,
    pub text: Option<String>,
    pub tooltip: Option<String>,
}

/// Excel's Hyperlink style: theme blue, underlined.
const LINK_COLOR: &str = "0563C1";

fn parse_target(wb: &xle_core::Workbook, meta: &crate::meta::Meta, t: &str) -> R<(LinkTarget, String)> {
    let t = t.trim();
    let lower = t.to_ascii_lowercase();
    if ["http://", "https://", "mailto:", "ftp://", "file:", "tel:"].iter().any(|p| lower.starts_with(p)) {
        // Spaces in a path, subject or query are encoded as Excel does (mailto:a@b.c?subject=Q3 report);
        // a space in the host or mail address, or any other whitespace, is refused.
        let rest =
            t.split_once("://").map(|(_, r)| r).unwrap_or_else(|| t.split_once(':').map(|(_, r)| r).unwrap_or(t));
        let head = rest.split(['/', '?', '#']).next().unwrap_or("");
        if head.contains(char::is_whitespace) || t.contains(|c: char| c.is_whitespace() && c != ' ') {
            return err(format!("{t:?}: a web or mail address has no spaces (in a path or subject they become %20)"));
        }
        return Ok((LinkTarget::Address(t.replace(' ', "%20")), t.to_string()));
    }
    if lower.starts_with("www.") {
        let u = format!("https://{t}");
        return Ok((LinkTarget::Address(u.clone()), t.to_string()));
    }
    let place = t.strip_prefix('#').unwrap_or(t);
    let sheets = wb.sheet_names();
    if let Some((s, a)) = split_sheet(place) {
        let sheet = sheets
            .iter()
            .find(|x| x.eq_ignore_ascii_case(&s))
            .ok_or_else(|| E(format!("link target {t:?}: no sheet named {s:?}; sheets: {}", sheets.join(", "))))?;
        let a = a.replace('$', "");
        if CellRef::parse(&a).is_err() && xle_core::Range::parse(&a).is_none() {
            return err(format!("link target {t:?}: {a:?} is not a cell or range"));
        }
        let loc = format!("{}!{a}", quote_sheet(sheet));
        return Ok((LinkTarget::Location(loc.clone()), loc));
    }
    if meta.find_name(place, None).is_some() || meta.find_table(place).is_some() {
        return Ok((LinkTarget::Location(place.to_string()), place.to_string()));
    }
    err(format!(
        "link target {t:?}: give a web address (https://…), mailto:…, or a place in the workbook ('Sheet 2'!A1, a defined name or a table)"
    ))
}

pub fn links(bytes: &[u8], specs: &[LinkSpec], sheet: Option<&str>, style: bool) -> R<(Vec<u8>, Value)> {
    if specs.is_empty() {
        return err("no links given: pass a cell and where it goes (or remove)");
    }
    let mut d = crate::Doc::open(bytes.to_vec())?;
    let mut done = vec![];
    let mut changes = vec![];
    let mut styler = crate::style::Styler::new();
    for s in specs {
        let (sh, a1) = match split_sheet(&s.cell) {
            Some((x, a)) => (Some(x), a),
            None => (sheet.map(str::to_string), s.cell.trim().to_string()),
        };
        let sh = match sh {
            Some(x) => {
                d.wb.sheet_names()
                    .into_iter()
                    .find(|n| n.eq_ignore_ascii_case(&x))
                    .ok_or_else(|| E(format!("{}: no sheet named {x:?}", s.cell)))?
            }
            None => crate::read::default_sheet(&d.wb)?,
        };
        let at = CellRef::parse(&a1.replace('$', ""))
            .map_err(|_| E(format!("{:?}: a link goes on one cell, e.g. B2 or Sales!B2", s.cell)))?;
        let label = format!("{}!{}", quote_sheet(&sh), at.to_a1());
        let Some(target) = &s.target else {
            if !d.wb.remove_hyperlink(&sh, at)? {
                return err(format!("{label} has no hyperlink to remove"));
            }
            done.push(json!({"cell": label, "link": null}));
            continue;
        };
        let (lt, shown) = parse_target(&d.wb, &d.meta, target)?;
        let replaced = d.wb.set_hyperlink(&sh, at, &lt, s.tooltip.as_deref())?;
        // The cell's text: as given, or the address when the cell is empty.
        let before = d.wb.get_cell(&sh, &at.to_a1())?;
        let empty = before.value == CellValue::Empty && before.formula.is_none();
        let text = s.text.clone().or_else(|| empty.then(|| shown.clone()));
        if let Some(t) = &text {
            if before.formula.is_some() {
                return err(format!("{label} holds a formula; leave out text to keep it, or clear the cell first"));
            }
            d.wb.set_value(&sh, &at.to_a1(), CellValue::String(t.clone()))?;
            changes.push(
                json!({"cell": label, "before": crate::util::value_json(&before.value, None, &d.meta), "after": t}),
            );
        }
        if style {
            let mut spec = crate::style::StyleSpec::default();
            spec.change.font_color = Some(crate::style::color(LINK_COLOR)?);
            spec.change.underline = Some(true);
            styler.apply(&mut d.wb, &sh, &[at], &spec)?;
        }
        let mut o = json!({"cell": label, "link": shown});
        if replaced {
            o["replaced"] = json!(true);
        }
        done.push(o);
    }
    let out = d.wb.save()?;
    let mut rep =
        json!({"links": done, "cells_set": changes.len(), "changes": changes, "settings_changed": ["hyperlinks"]});
    if styler.count() > 0 {
        rep["cells_styled"] = json!(styler.count());
    }
    crate::add_notes(&mut rep, d.wb.take_notes());
    Ok((out, rep))
}

/// Text report for the CLI and MCP.
pub fn report_text(rep: &Value) -> String {
    let mut s = String::new();
    for l in rep["links"].as_array().into_iter().flatten() {
        let cell = l["cell"].as_str().unwrap_or("");
        match l["link"].as_str() {
            None => s.push_str(&format!("link removed from {cell}\n")),
            Some(t) => s.push_str(&format!(
                "{cell} links to {t}{}\n",
                if l["replaced"] == json!(true) { " (replaced the old link)" } else { "" }
            )),
        }
    }
    s
}
