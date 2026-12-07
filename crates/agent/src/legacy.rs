//! Legacy and other spreadsheet formats (.xls, .xlsb, .ods) read with
//! calamine and written as a new .xlsx. What carries over: sheets (and whether
//! they are hidden), values (dates keep a date format), formulas with their
//! last results, merged cells (.xls, .xlsb) and defined names. What does not:
//! formatting, column widths, charts, images, comments, validation,
//! conditional formats, pivot tables (their values stay), macros. The report
//! lists what was found and what was left behind.

use crate::util::{err, quote_sheet, E, R};
use calamine::{open_workbook_auto_from_rs, Data, Reader, SheetType, SheetVisible, Sheets};
use serde_json::{json, Value};
use std::io::Cursor;
use xle_core::{CellRef, CellValue, Range, Workbook};

/// Which non-xlsx format the bytes are, if any.
pub fn kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        // OLE: a legacy .xls, or an encrypted .xlsx (which calamine cannot read either).
        return Some("xls");
    }
    if bytes.starts_with(b"PK") {
        let z = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
        let names: Vec<String> = z.file_names().filter_map(|n| n.ok()).map(|n| n.into_owned()).collect();
        if names.iter().any(|n| n.eq_ignore_ascii_case("xl/workbook.bin")) {
            return Some("xlsb");
        }
        if names.iter().any(|n| n == "content.xml") && names.iter().any(|n| n == "mimetype") {
            return Some("ods");
        }
    }
    None
}

/// OpenFormula (`of:=SUM([.A1:.B2];[$Other.C3])`) to Excel syntax, or None
/// when the formula uses something this conversion does not handle.
pub fn ods_formula(f: &str) -> Option<String> {
    let body = f.strip_prefix("of:").unwrap_or(f);
    let body = body.strip_prefix('=').unwrap_or(body);
    let mut out = String::new();
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push('"');
                for d in chars.by_ref() {
                    out.push(d);
                    if d == '"' {
                        break;
                    }
                }
            }
            '[' => {
                let mut r = String::new();
                for d in chars.by_ref() {
                    if d == ']' {
                        break;
                    }
                    r.push(d);
                }
                out.push_str(&ods_ref(&r)?);
            }
            ';' => out.push(','),
            _ => out.push(c),
        }
    }
    (!out.contains(['[', ']'])).then_some(out)
}

/// `.A1`, `.A1:.B2`, `$Sheet1.A1`, `'My sheet'.A1:.B2` -> Excel reference.
fn ods_ref(r: &str) -> Option<String> {
    let one = |p: &str| -> Option<(Option<String>, String)> {
        let p = p.trim();
        let i = p.rfind('.')?;
        let (sh, cell) = (&p[..i], &p[i + 1..]);
        let sh = sh.trim_start_matches('$');
        let sheet = if sh.is_empty() { None } else { Some(sh.trim_matches('\'').replace("''", "'")) };
        if cell.is_empty() || cell.contains(['#', '\'']) {
            return None;
        }
        Some((sheet, cell.to_string()))
    };
    let (a, b) = match r.split_once(':') {
        Some((x, y)) => (one(x)?, Some(one(y)?)),
        None => (one(r)?, None),
    };
    let prefix = a.0.as_deref().map(|s| format!("{}!", xle_core::sheets::quote_sheet_name(s))).unwrap_or_default();
    Some(match b {
        Some((s2, c2)) if s2.is_none() || s2 == a.0 => format!("{prefix}{}:{c2}", a.1),
        Some(_) => return None,
        None => format!("{prefix}{}", a.1),
    })
}

/// calamine writes add-in and newer functions as `User(_xlfn.CONCAT,B7,B15)`:
/// turn that into `_xlfn.CONCAT(B7,B15)`. Unresolved names (`[PtgNameX]`) stay
/// and make the formula unusable.
pub fn fix_user_calls(f: &str) -> String {
    let b = f.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    let mut last = 0;
    let mut quoted = false;
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            quoted = !quoted;
        } else if !quoted && f[i..].starts_with("User(") && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let after = &f[i + 5..];
            let end = after.find([',', ')']).unwrap_or(after.len());
            let name = &after[..end];
            if !name.is_empty() && !name.contains(['[', '"', ' ', '(']) {
                out.push_str(&f[last..i]);
                out.push_str(name);
                out.push('(');
                let skip = if after[end..].starts_with(',') { end + 1 } else { end };
                i += 5 + skip;
                last = i;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&f[last..]);
    out
}

/// A formula from calamine that can be written as is.
fn usable(f: &str) -> bool {
    let f = f.trim();
    let l = f.to_ascii_lowercase();
    if f.is_empty() || l.contains("unsupported") || l.contains("ptg") {
        return false;
    }
    let mut depth = 0i32;
    let mut quoted = false;
    for c in f.chars() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0 && !quoted
}

fn value_of(d: &Data) -> Option<(CellValue, Option<&'static str>)> {
    Some(match d {
        Data::Empty => return None,
        Data::Int(i) => (CellValue::Number(*i as f64), None),
        Data::Float(f) => (CellValue::Number(*f), None),
        Data::String(s) => (CellValue::String(s.clone()), None),
        Data::Bool(b) => (CellValue::Bool(*b), None),
        Data::Error(e) => (CellValue::Error(e.to_string()), None),
        Data::DateTime(dt) => {
            let v = dt.as_f64();
            let fmt = if dt.is_duration() {
                "[h]:mm:ss"
            } else if v.fract() == 0.0 {
                "yyyy-mm-dd"
            } else if v < 1.0 {
                "hh:mm:ss"
            } else {
                "yyyy-mm-dd hh:mm:ss"
            };
            (CellValue::Number(v), Some(fmt))
        }
        Data::DateTimeIso(s) => match crate::util::iso_to_serial(s, false) {
            Some(v) => (CellValue::Number(v), Some(if s.len() > 10 { "yyyy-mm-dd hh:mm:ss" } else { "yyyy-mm-dd" })),
            None => (CellValue::String(s.clone()), None),
        },
        Data::DurationIso(s) => (CellValue::String(s.clone()), None),
    })
}

/// Read a .xls / .xlsb / .ods file and write it as a new .xlsx.
/// Returns (the new workbook's skeleton: sheets, hidden flags and names
/// without cells; new bytes; report).
pub fn import(bytes: &[u8]) -> R<(Vec<u8>, Vec<u8>, Value)> {
    // The reader asserts on some damaged files; report that as an error, not a crash.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| import_inner(bytes)));
    std::panic::set_hook(hook);
    r.unwrap_or_else(|p| {
        let why = p
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        err(format!(
            "the .xls/.xlsb/.ods reader failed on this file ({}); it may be damaged or use something the reader does not support. Open it in Excel or LibreOffice and save it as .xlsx",
            crate::util::truncate(&why, 120)
        ))
    })
}

fn import_inner(bytes: &[u8]) -> R<(Vec<u8>, Vec<u8>, Value)> {
    let k = kind(bytes).ok_or_else(|| E("not a .xls, .xlsb or .ods file".into()))?;
    xle_core::check_zip_bytes(bytes)?;
    let mut book = open_workbook_auto_from_rs(Cursor::new(bytes.to_vec())).map_err(|e| {
        E(format!(
            "cannot read this {k} file ({e}){}",
            if k == "xls" { "; if it is a password-protected .xlsx, remove the password in Excel first" } else { "" }
        ))
    })?;
    let meta: Vec<calamine::Sheet> = book.sheets_metadata().to_vec();
    let mut not_carried: Vec<String> = vec![
        "formatting (fonts, fills, borders, number formats other than dates, alignment), column widths and row heights"
            .into(),
    ];
    let mut skipped_sheets = vec![];
    let mut names: Vec<String> = vec![];
    for s in &meta {
        match s.typ {
            SheetType::WorkSheet => {
                let mut n: String = s
                    .name
                    .chars()
                    .filter(|c| !matches!(c, ':' | '\\' | '/' | '?' | '*' | '[' | ']'))
                    .take(31)
                    .collect();
                if n.trim().is_empty() || names.iter().any(|m| m.eq_ignore_ascii_case(&n)) {
                    n = format!("Sheet{}", names.len() + 1);
                }
                names.push(n);
            }
            other => skipped_sheets.push(format!("{} ({other:?})", s.name)),
        }
    }
    if names.is_empty() {
        return err("the file has no worksheets to import");
    }
    if !skipped_sheets.is_empty() {
        not_carried.push(format!("chart, dialog and macro sheets: {}", skipped_sheets.join(", ")));
    }
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let blank = xle_core::blank_xlsx(&refs)?;
    let mut wb = Workbook::open(blank)?;
    let ws_meta: Vec<&calamine::Sheet> = meta.iter().filter(|s| s.typ == SheetType::WorkSheet).collect();
    for (src, name) in ws_meta.iter().zip(&names) {
        let state = match src.visible {
            SheetVisible::Hidden => "hidden",
            SheetVisible::VeryHidden => "veryHidden",
            SheetVisible::Visible => continue,
        };
        let _ = wb.set_sheet_state(name, state);
    }
    // Defined names.
    let mut names_added = 0;
    let mut names_skipped = vec![];
    for (n, f) in book.defined_names().to_vec() {
        let text = if k == "ods" { ods_formula(&f) } else { Some(f.trim().trim_start_matches('=').to_string()) };
        let Some(t) = text.filter(|t| usable(t) && !t.contains("#REF")) else {
            names_skipped.push(n);
            continue;
        };
        let (nm, local) = if let Some(base) = n.strip_prefix("_xlnm.").or(match n.as_str() {
            "Print_Area" | "Print_Titles" => Some(n.as_str()),
            _ => None,
        }) {
            // Built-in names are sheet-scoped: take the sheet from the reference.
            let sheet = xle_core::refs::refs(&t).first().and_then(|r| r.sheet.clone());
            let idx = sheet.and_then(|s| names.iter().position(|m| m.eq_ignore_ascii_case(&s)));
            match idx {
                Some(i) => (format!("_xlnm.{base}"), Some(i)),
                None => {
                    names_skipped.push(n);
                    continue;
                }
            }
        } else {
            (n.clone(), None)
        };
        if wb.add_defined_name(&nm, &t, local).is_ok() {
            names_added += 1;
        } else {
            names_skipped.push(n);
        }
    }
    let skeleton = wb.save()?;
    let mut wb = Workbook::open(skeleton.clone())?;
    let mut fmt_styles: std::collections::HashMap<&'static str, u32> = Default::default();
    let (mut values, mut formulas, mut dropped_formulas, mut merges) = (0usize, 0usize, 0usize, 0usize);
    let mut uncached = 0usize;
    let mut dropped_examples: Vec<String> = vec![];
    let mut sheets_out = vec![];
    for (src, name) in ws_meta.iter().zip(&names) {
        let range = book.worksheet_range(&src.name).map_err(|e| E(format!("sheet {:?}: {e}", src.name)))?;
        let frange = book.worksheet_formula(&src.name).ok();
        let mut n_vals = 0usize;
        if let Some((r0, c0)) = range.start() {
            for (r, c, d) in range.used_cells() {
                let Some((v, fmt)) = value_of(d) else { continue };
                let at = CellRef { row: r0 + r as u32 + 1, col: c0 + c as u32 + 1 };
                wb.set_value(name, &at.to_a1(), v)?;
                n_vals += 1;
                if let Some(f) = fmt {
                    let xf = match fmt_styles.get(f) {
                        Some(x) => *x,
                        None => {
                            let x = wb.derive_style(
                                0,
                                &xle_core::StyleChange { num_fmt: Some(f.into()), ..Default::default() },
                            )?;
                            fmt_styles.insert(f, x);
                            x
                        }
                    };
                    wb.set_style(name, &at.to_a1(), xf)?;
                }
            }
        }
        values += n_vals;
        let mut n_f = 0usize;
        if let Some(fr) = &frange {
            if let Some((r0, c0)) = fr.start() {
                for (r, c, f) in fr.used_cells() {
                    if f.trim().is_empty() {
                        continue;
                    }
                    let at = CellRef { row: r0 + r as u32 + 1, col: c0 + c as u32 + 1 };
                    let text = if k == "ods" {
                        ods_formula(f)
                    } else {
                        Some(fix_user_calls(f.trim().trim_start_matches('=')))
                    };
                    match text.filter(|t| usable(t)) {
                        Some(t) => {
                            // The reader returns 0 for some text results and `Err:5xx` text for
                            // .ods errors: such results are recomputed below, not trusted.
                            let cached =
                                range.get_value((at.row - 1, at.col - 1)).and_then(value_of).map(|(v, _)| v).filter(
                                    |v| match v {
                                        CellValue::Number(n) => *n != 0.0,
                                        CellValue::String(t) => !t.starts_with("Err:"),
                                        _ => true,
                                    },
                                );
                            if cached.is_none() {
                                uncached += 1;
                            }
                            wb.set_formula(name, &at.to_a1(), &t)?;
                            if let Some(v) = cached {
                                wb.set_cached_value(name, &at.to_a1(), v)?;
                            }
                            n_f += 1;
                        }
                        None => {
                            dropped_formulas += 1;
                            if dropped_examples.len() < 5 {
                                dropped_examples.push(format!("{}!{}", quote_sheet(name), at.to_a1()));
                            }
                        }
                    }
                }
            }
        }
        formulas += n_f;
        // Merged cells.
        let dims = match &mut book {
            Sheets::Xls(x) => x.merge_cells_by_sheet_name(&src.name).unwrap_or_default(),
            Sheets::Xlsb(x) => x.merge_cells_by_sheet_name(&src.name).unwrap_or_default(),
            _ => vec![],
        };
        let mut n_m = 0;
        for d in dims {
            let r = Range {
                first: CellRef { row: d.start.0 + 1, col: d.start.1 + 1 },
                last: CellRef { row: d.end.0 + 1, col: d.end.1 + 1 },
            };
            if r.first != r.last && wb.merge(name, r).is_ok() {
                n_m += 1;
            }
        }
        merges += n_m;
        let mut so = json!({"sheet": name, "values": n_vals, "formulas": n_f, "merged": n_m});
        if !matches!(src.visible, SheetVisible::Visible) {
            so["hidden"] = json!(true);
        }
        if *name != src.name {
            so["renamed_from"] = json!(src.name);
        }
        sheets_out.push(so);
    }
    if dropped_formulas > 0 {
        not_carried.push(format!(
            "{dropped_formulas} formula(s) the reader could not decode, kept as their last values ({}{})",
            dropped_examples.join(", "),
            if dropped_formulas > dropped_examples.len() { ", …" } else { "" }
        ));
    }
    if !names_skipped.is_empty() {
        let l: Vec<String> = names_skipped.iter().take(8).cloned().collect();
        not_carried.push(format!(
            "{} defined name(s) that could not be decoded: {}{}",
            names_skipped.len(),
            l.join(", "),
            if names_skipped.len() > 8 { ", …" } else { "" }
        ));
    }
    if book.vba_project().ok().flatten().is_some() {
        not_carried.push("VBA macros (the .xlsx has none; re-create them in Excel and save as .xlsm)".into());
    }
    if let Some(p) = book.pictures().filter(|p| !p.is_empty()) {
        not_carried.push(format!("{} image(s)", p.len()));
    }
    if k == "ods" {
        not_carried.push("merged cells (the reader does not expose them for .ods)".into());
    }
    if k == "xls" {
        not_carried.push(
            "formulas the reader cannot see at all (rare: references built with intersection or union operators) arrive as their values"
                .into(),
        );
    }
    not_carried.push(
        "charts, comments, data validation, conditional formatting, hyperlinks, pivot tables (their values are kept), \
         frozen panes, print settings and protection, if the file had any"
            .into(),
    );
    let mut out = wb.save()?;
    let mut computed = 0u64;
    if uncached > 0 {
        // Results the file did not give us reliably: compute what can be trusted;
        // Excel calculates the rest when the file is opened.
        if let Ok((b2, c)) = crate::recalc(&out, &out, true) {
            computed = c["cached_values_written"].as_u64().unwrap_or(0);
            out = b2;
        }
    }
    let mut rep = json!({
        "imported": {
            "format": k,
            "results_recomputed": computed,
            "results_left_for_excel": (uncached as u64).saturating_sub(computed),
            "sheets": sheets_out,
            "values": values,
            "formulas": formulas,
            "merged": merges,
            "names": names_added,
        },
        "created": names,
        "not_carried_over": not_carried,
        "cells_set": 0,
        "changes": [],
    });
    if merges > 0 {
        rep["settings_changed"] = json!(["mergeCells"]);
    }
    Ok((skeleton, out, rep))
}

/// Text rendering of a legacy import report.
pub fn import_text(r: &Value) -> String {
    let i = &r["imported"];
    let mut s = format!(
        "imported a .{} file: {} sheet(s), {} values, {} formulas (with their last results), {} merged ranges, {} defined names\n",
        i["format"].as_str().unwrap_or(""),
        i["sheets"].as_array().map(|a| a.len()).unwrap_or(0),
        i["values"],
        i["formulas"],
        i["merged"],
        i["names"]
    );
    let (rc, left) = (i["results_recomputed"].as_u64().unwrap_or(0), i["results_left_for_excel"].as_u64().unwrap_or(0));
    if rc + left > 0 {
        s.push_str(&format!(
            "  {} formula result(s) were not stored readably in the file: {rc} computed now, {left} will be calculated when the file is opened in Excel\n",
            rc + left
        ));
    }
    for sh in i["sheets"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "  {}: {} values, {} formulas{}{}\n",
            quote_sheet(sh["sheet"].as_str().unwrap_or("")),
            sh["values"],
            sh["formulas"],
            if sh["hidden"] == json!(true) { ", hidden" } else { "" },
            sh["renamed_from"].as_str().map(|o| format!(" (was {o:?})")).unwrap_or_default()
        ));
    }
    s.push_str("not carried over:\n");
    for x in r["not_carried_over"].as_array().into_iter().flatten() {
        s.push_str(&format!("  - {}\n", x.as_str().unwrap_or("")));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ods_formulas() {
        assert_eq!(ods_formula("of:=SUM([.A1:.B2];[.C3])").as_deref(), Some("SUM(A1:B2,C3)"));
        assert_eq!(ods_formula("of:=[$Sheet2.A1]*2").as_deref(), Some("Sheet2!A1*2"));
        assert_eq!(ods_formula("of:=['My sheet'.$A$1]").as_deref(), Some("'My sheet'!$A$1"));
        assert_eq!(ods_formula("of:=IF([.A1]=\"x;y\";1;2)").as_deref(), Some("IF(A1=\"x;y\",1,2)"));
        assert_eq!(ods_formula("of:=[.A1:$Other.B2]"), None);
    }
    #[test]
    fn user_calls() {
        assert_eq!(fix_user_calls("User(_xlfn.CONCAT,B7,B15)&\"User(x)\""), "_xlfn.CONCAT(B7,B15)&\"User(x)\"");
        assert_eq!(fix_user_calls("1+User(MYFN)"), "1+MYFN()");
        assert_eq!(fix_user_calls("User([PtgNameX],1)"), "User([PtgNameX],1)");
    }
    #[test]
    fn usable_formulas() {
        assert!(usable("SUM(A1:A3)"));
        assert!(!usable("Unsupported ptg: 1c"));
        assert!(!usable("SUM(A1"));
        assert!(usable("IF(A1=\")\",1,2)"));
    }
}
