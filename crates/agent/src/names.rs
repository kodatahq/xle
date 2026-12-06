//! Defined names (Formulas > Name Manager): create one, point it somewhere else, or delete it.
//! Only `workbook.xml` changes; formulas that use the name are recalculated afterwards.

use crate::util::{err, quote_sheet, split_sheet, E, R};
use serde_json::{json, Value};
use xle_core::cellref::col_to_letters;
use xle_core::xml::{unescape, TokKind, Tokenizer};
use xle_core::{Range, Workbook};

/// What to do with a name.
pub struct NameArgs<'a> {
    pub name: &'a str,
    /// Range, constant or formula the name refers to (`Inputs!B2`, `B2:B9`, `0.2`, `=SUM(…)`).
    pub refers_to: Option<&'a str>,
    /// Sheet the name is local to (Excel's "Scope"); workbook scope when None.
    pub scope: Option<&'a str>,
    /// Sheet for references without one (default: the first visible worksheet).
    pub sheet: Option<&'a str>,
    pub remove: bool,
    /// Delete a name that formulas still use (they show #NAME? afterwards, as in Excel).
    pub force: bool,
}

/// Apply `a` and return the new bytes plus a report. Formulas that use a changed or removed
/// name get recalculated cached values (`recalc_on_open` as for other writes).
pub fn define_name(bytes: &[u8], a: &NameArgs, recalc_on_open: bool) -> R<(Vec<u8>, Value)> {
    if !a.remove {
        xle_core::check_defined_name(a.name)?;
    } else if a.name.is_empty() {
        return err("which name? none given");
    }
    let mut wb = Workbook::open(bytes.to_vec())?;
    wb.options.recalc_on_open = recalc_on_open;
    let names = wb.sheet_names();
    let local = match a.scope {
        None => None,
        Some(s) => Some(
            names
                .iter()
                .position(|x| x.eq_ignore_ascii_case(s))
                .ok_or_else(|| E(format!("scope: no sheet named {s:?}; sheets: {}", names.join(", "))))?,
        ),
    };
    let scope_text = match local {
        Some(i) => format!("sheet {}", quote_sheet(&names[i])),
        None => "workbook".to_string(),
    };
    let users = uses(&mut wb, a.name)?;
    let mut report = json!({"cells_set": 0, "changes": [], "settings_changed": ["definedNames"]});
    let changed;
    if a.remove {
        if a.refers_to.is_some() {
            return err("pass either a reference to define the name, or remove, not both");
        }
        if !users.is_empty() && !a.force {
            return err(format!(
                "{} is used by {} formula(s) or rule(s) ({}); deleting it turns them into #NAME? errors. Point it somewhere else instead, or pass force to delete anyway",
                a.name,
                users.len(),
                few(&users)
            ));
        }
        let old = wb.remove_defined_name(a.name, local)?.ok_or_else(|| {
            E(format!("no defined name {:?} with {scope_text} scope; existing: {}", a.name, list(&mut wb)))
        })?;
        report["name_removed"] = json!({"name": a.name, "scope": scope_text, "was": format!("={old}")});
        if !users.is_empty() {
            report["now_name_errors"] = json!(users);
        }
        changed = !users.is_empty();
    } else {
        let to = a.refers_to.ok_or_else(|| E("a name needs what it refers to: a range (Inputs!B2), a constant (0.2) or a formula (=SUM(…)), or remove".into()))?;
        let f = normalize(&wb, to, a.sheet)?;
        let other_scopes: Vec<String> = wb
            .defined_names_raw()?
            .into_iter()
            .filter(|(n, l, _)| n.eq_ignore_ascii_case(a.name) && *l != local)
            .map(|(_, l, _)| match l {
                Some(i) => format!("sheet {}", names.get(i).map(|s| quote_sheet(s)).unwrap_or_else(|| i.to_string())),
                None => "workbook".into(),
            })
            .collect();
        let old = wb.set_defined_name(a.name, &f, local)?;
        if old.is_none() && !other_scopes.is_empty() {
            crate::add_notes(
                &mut report,
                vec![format!(
                    "{} also exists with {} scope; that one is unchanged (pass scope to change it). Formulas on a sheet with its own {} use the sheet's",
                    a.name,
                    other_scopes.join(", "),
                    a.name
                )],
            );
        }
        let mut o = json!({"name": a.name, "refers_to": format!("={f}"), "scope": scope_text});
        if let Some(old) = &old {
            o["was"] = json!(format!("={old}"));
        }
        changed = old.as_deref().is_some_and(|x| x != f) && !users.is_empty();
        report[if old.is_some() { "name_changed" } else { "name_defined" }] = o;
        if old.is_some() && !users.is_empty() {
            report["used_by"] = json!(users);
        }
    }
    let out = wb.save()?;
    crate::add_notes(&mut report, wb.take_notes());
    if changed {
        // Formulas that use the name now read other cells: store their new results.
        let (b2, c) = crate::recalc(bytes, &out, recalc_on_open)?;
        report["recalc"] = c;
        return Ok((b2, report));
    }
    Ok((out, report))
}

/// A1 ranges become absolute and sheet-qualified (`Inputs!B2` → `Inputs!$B$2`), as Excel's Name
/// Manager stores them; constants and formulas are kept as given. Sheets they name must exist.
fn normalize(wb: &Workbook, to: &str, sheet: Option<&str>) -> R<String> {
    let t = to.trim();
    let t = t.strip_prefix('=').unwrap_or(t).trim();
    if t.is_empty() {
        return err("the reference is empty");
    }
    let names = wb.sheet_names();
    let find = |s: &str| {
        names
            .iter()
            .find(|x| x.eq_ignore_ascii_case(s))
            .cloned()
            .ok_or_else(|| E(format!("no sheet named {s:?}; sheets: {}", names.join(", "))))
    };
    let (sh, area) = match split_sheet(t) {
        Some((s, a)) => (Some(s), a),
        None => (None, t.to_string()),
    };
    if let Some(r) = Range::parse(&area.replace('$', "")) {
        let s = match sh.or(sheet.map(str::to_string)) {
            Some(s) => find(&s)?,
            None => crate::read::default_sheet(wb)?,
        };
        let a1 = |c: xle_core::CellRef| format!("${}${}", col_to_letters(c.col), c.row);
        let area = if r.first == r.last { a1(r.first) } else { format!("{}:{}", a1(r.first), a1(r.last)) };
        return Ok(format!("{}!{area}", quote_sheet(&s)));
    }
    for r in xle_core::refs::refs(t) {
        if let (Some(s), false) = (&r.sheet, r.multi_or_external) {
            find(s)?;
        }
    }
    Ok(t.to_string())
}

/// Formulas, rules and names that use `name`: worksheet cells (`<f>`), conditional formats and
/// validation (`<formula>`, `<formula1/2>`, also in extLst), chart series (`<c:f>`) and other
/// defined names.
fn uses(wb: &mut Workbook, name: &str) -> R<Vec<String>> {
    let mut out = vec![];
    for (n, _, text) in wb.defined_names_raw()? {
        if !n.eq_ignore_ascii_case(name) && mentions(&text, name) {
            out.push(format!("name {n}"));
        }
    }
    let sheets: Vec<(String, Option<String>)> = wb.sheets().iter().map(|s| (s.name.clone(), s.part.clone())).collect();
    let mut parts: Vec<(String, String)> =
        sheets.into_iter().filter_map(|(n, p)| p.map(|p| (quote_sheet(&n), p))).collect();
    parts.extend(wb.part_names().into_iter().filter(|p| p.starts_with("xl/charts/chart")).map(|p| (p.clone(), p)));
    for (label, part) in parts {
        let Some(x) = wb.read_part(&part)? else { continue };
        if !contains_ci(&x, name.as_bytes()) {
            continue;
        }
        let mut tz = Tokenizer::new(&x);
        let mut cell = String::new();
        while let Some(t) = tz.next_tok()? {
            if t.kind == TokKind::Start && t.local(&x) == b"c" {
                cell = t.attr(&x, b"r").map(|v| String::from_utf8_lossy(v).into_owned()).unwrap_or_default();
            }
            if t.kind != TokKind::Start || !matches!(t.local(&x), b"f" | b"formula" | b"formula1" | b"formula2") {
                continue;
            }
            let what = if t.local(&x) == b"f" && !part.starts_with("xl/charts/") {
                format!("{label}!{cell}")
            } else if part.starts_with("xl/charts/") {
                format!("chart {part}")
            } else {
                format!("{label} rule")
            };
            let s = tz.position();
            let e = tz.skip_to_end()?;
            if mentions(&unescape(&x[s..e]), name) && !out.contains(&what) {
                out.push(what);
            }
        }
    }
    Ok(out)
}

fn contains_ci(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

/// Whether formula text uses `name` as a name: a whole identifier outside string literals, not a
/// function call (`name(`), and not part of a longer name or a sheet name (`name!A1`).
pub fn mentions(formula: &str, name: &str) -> bool {
    let b = formula.as_bytes();
    let n = name.len();
    let ident = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'\\') || c >= 0x80;
    let mut i = 0;
    let mut in_str = false;
    let mut in_quote = false;
    while i < b.len() {
        let c = b[i];
        if in_str {
            in_str = c != b'"';
            i += 1;
            continue;
        }
        if in_quote {
            in_quote = c != b'\'';
            i += 1;
            continue;
        }
        match c {
            b'"' => in_str = true,
            b'\'' => in_quote = true,
            _ if i + n <= b.len()
                && b[i..i + n].eq_ignore_ascii_case(name.as_bytes())
                && (i == 0 || !ident(b[i - 1]))
                && b.get(i + n).is_none_or(|&x| !ident(x) && x != b'(' && x != b'!') =>
            {
                return true
            }
            _ => {}
        }
        i += 1;
    }
    false
}

fn few(v: &[String]) -> String {
    let mut s = v.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > 5 {
        s.push_str(", …");
    }
    s
}

fn list(wb: &mut Workbook) -> String {
    let v: Vec<String> = wb.defined_names_raw().unwrap_or_default().into_iter().map(|(n, _, _)| n).collect();
    if v.is_empty() {
        "none".into()
    } else {
        few(&v)
    }
}

/// Text report for the CLI and MCP.
pub fn report_text(rep: &Value) -> String {
    let mut s = String::new();
    if let Some(o) = rep.get("name_defined").or(rep.get("name_changed")) {
        let verb = if rep.get("name_changed").is_some() { "changed" } else { "defined" };
        s.push_str(&format!(
            "name {} {verb}: {}{} ({} scope)\n",
            o["name"].as_str().unwrap_or(""),
            o["refers_to"].as_str().unwrap_or(""),
            o["was"].as_str().map(|w| format!(" (was {w})")).unwrap_or_default(),
            o["scope"].as_str().unwrap_or("")
        ));
    }
    if let Some(o) = rep.get("name_removed") {
        s.push_str(&format!(
            "name {} removed (was {}, {} scope)\n",
            o["name"].as_str().unwrap_or(""),
            o["was"].as_str().unwrap_or(""),
            o["scope"].as_str().unwrap_or("")
        ));
    }
    for (k, label) in [("used_by", "used by"), ("now_name_errors", "now #NAME? in")] {
        if let Some(v) = rep[k].as_array() {
            let v: Vec<String> = v.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
            s.push_str(&format!("  {label}: {}\n", few(&v)));
        }
    }
    let mine = ["name_defined", "name_changed", "name_removed"].iter().any(|k| rep.get(*k).is_some());
    if mine && rep.get("recalc").is_some() {
        s.push_str(&crate::recalc_text(&rep["recalc"]));
    }
    s
}
