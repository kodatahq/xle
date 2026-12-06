//! Deleting a sheet. References to it are found by renaming the sheet to a
//! unique sentinel name in a scratch copy: the rename machinery rewrites every
//! kind of reference (cell formulas, defined names, conditional formats,
//! validations, charts, pivot sources, hyperlinks, controls…), so every part it
//! changes outside the deleted sheet's own parts refers to the sheet.
//!
//! Without `force`, any reference makes the delete refuse (listing them). With
//! `force`, references in cell formulas and defined names become `#REF!`, as
//! Excel does; references from charts, pivots, conditional formats,
//! validation, links or controls still refuse, because those would break
//! silently.

use crate::error::{Error, Result};
use crate::rels::{self, parse_rels, rels_path_for, resolve_target};
use crate::structure::{apply_splices, offset_in, rewrite_texts};
use crate::workbook::{SheetKind, Workbook};
use crate::xml::{unescape, TokKind, Tokenizer};
use std::collections::{BTreeSet, HashSet};

const SENTINEL: &str = "XLEDELETEDSHEET7F3A";

/// What a delete did, for reports.
#[derive(Debug, Default, Clone)]
pub struct DeleteReport {
    pub sheet: String,
    /// Parts removed with the sheet (its worksheet part, drawings, charts, comments, tables…).
    pub parts_removed: Vec<String>,
    /// Formula cells (`Sheet!A1`) and defined names whose references became `#REF!`.
    pub ref_errors: Vec<String>,
    /// Formula cells that name the sheet inside text (INDIRECT), left as they are.
    pub text_mentions: Vec<String>,
    /// Sheet-scoped defined names removed with the sheet.
    pub names_removed: Vec<String>,
}

/// Replace `SENTINEL!` prefixes with `#REF!` (`Sheet!A1` -> `#REF!A1`, as Excel shows it).
fn to_ref_error(text: &str) -> Option<String> {
    text.contains(SENTINEL).then(|| text.replace(&format!("{SENTINEL}!"), "#REF!"))
}

/// Which rules, links or controls of a worksheet still name the sentinel:
/// (kind, where), e.g. ("validation", "D2:D11").
fn sentinel_uses(xml: &[u8]) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = vec![];
    let mut tz = Tokenizer::new(xml);
    // The enclosing rule element and its range.
    let mut ctx: Option<(&'static str, String)> = None;
    let has = |b: &[u8]| memchr::memmem::find(b, SENTINEL.as_bytes()).is_some();
    while let Ok(Some(t)) = tz.next_tok() {
        let raw = &xml[t.start..t.end];
        match t.kind {
            TokKind::Start | TokKind::Empty => {
                let l = t.local(xml);
                let sq = |k: &[u8]| t.attr(xml, k).map(|v| unescape(v).into_owned()).unwrap_or_default();
                let kind: Option<&'static str> = match l {
                    b"conditionalFormatting" => Some("conditional format"),
                    b"dataValidation" => Some("validation"),
                    _ => None,
                };
                if let Some(k) = kind {
                    ctx = Some((k, sq(b"sqref")));
                }
                if has(raw) {
                    let item = match l {
                        b"hyperlink" => Some(("link", sq(b"ref"))),
                        b"conditionalFormatting" | b"dataValidation" => ctx.clone(),
                        _ if ctx.is_some() => ctx.clone(),
                        _ => Some(("control", String::from_utf8_lossy(l).into_owned())),
                    };
                    if let Some(i) = item.filter(|i| !out.contains(i)) {
                        out.push(i);
                    }
                }
            }
            TokKind::Text if has(raw) => {
                if let Some(i) = ctx.clone().filter(|i| !out.contains(i)) {
                    out.push(i);
                }
            }
            TokKind::End if matches!(t.local(xml), b"conditionalFormatting" | b"dataValidation") => ctx = None,
            _ => {}
        }
    }
    out
}

impl Workbook {
    /// Parts reachable through relationships from `start` (itself included).
    fn reachable(&mut self, start: &[String]) -> Result<BTreeSet<String>> {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut todo: Vec<String> = start.to_vec();
        while let Some(p) = todo.pop() {
            let k = p.to_ascii_lowercase();
            if !seen.insert(k) {
                continue;
            }
            if let Some(rx) = self.pkg.read(&rels_path_for(&p))? {
                for r in parse_rels(&rx)?.into_iter().filter(|r| !r.external) {
                    todo.push(resolve_target(&p, &r.target));
                }
            }
        }
        Ok(seen)
    }

    /// Delete sheet `name` (see the module docs for how references are handled).
    pub fn delete_sheet(&mut self, name: &str, force: bool) -> Result<DeleteReport> {
        self.flush()?;
        let si = self.sheet_idx(name)?;
        let info = self.sheets[si].clone();
        let visible_left = self
            .sheets
            .iter()
            .enumerate()
            .filter(|(i, s)| *i != si && s.state == "visible" && s.kind != SheetKind::Other)
            .count();
        if visible_left == 0 {
            return Err(Error::Refused(format!(
                "{:?} is the only visible sheet; a workbook needs at least one",
                info.name
            )));
        }
        if self.sheets.iter().any(|s| s.name.eq_ignore_ascii_case(SENTINEL)) {
            return Err(Error::Refused("cannot check references in this workbook".into()));
        }
        let mut rep = DeleteReport { sheet: info.name.clone(), ..Default::default() };

        // Parts that belong to the sheet alone.
        let part = info.part.clone().ok_or_else(|| Error::Package(format!("sheet {name} has no part")))?;
        let own = self.reachable(std::slice::from_ref(&part))?;
        let mut others: Vec<String> = vec![];
        if let Some(rx) = self.pkg.read("_rels/.rels")? {
            for r in parse_rels(&rx)?.into_iter().filter(|r| !r.external) {
                others.push(resolve_target("", &r.target));
            }
        }
        let wb_part = self.wb_part.clone();
        let wb_rels = parse_rels(&self.pkg.read(&rels_path_for(&wb_part))?.unwrap_or_default())?;
        let sheet_rel = wb_rels
            .iter()
            .find(|r| !r.external && resolve_target(&wb_part, &r.target).eq_ignore_ascii_case(&part))
            .cloned()
            .ok_or_else(|| Error::Package(format!("no relationship to {part}")))?;
        // Everything reachable without going through the deleted sheet.
        let mut keep: BTreeSet<String> = BTreeSet::new();
        keep.insert(wb_part.to_ascii_lowercase());
        for o in &others {
            if !o.eq_ignore_ascii_case(&wb_part) {
                keep.extend(self.reachable(std::slice::from_ref(o))?);
            }
        }
        for r in wb_rels.iter().filter(|r| !r.external && r.id != sheet_rel.id) {
            keep.extend(self.reachable(&[resolve_target(&wb_part, &r.target)])?);
        }
        let removed: Vec<String> = own.iter().filter(|p| !keep.contains(*p)).cloned().collect();
        let removed_set: HashSet<String> = removed.iter().cloned().collect();

        // References: rename the sheet to a sentinel in a scratch copy and see what changes.
        let snapshot = self.pkg.save()?;
        let mut scratch = Workbook::open(snapshot)?;
        let rr = scratch.rename_sheet(&info.name, SENTINEL)?;
        rep.text_mentions = rr.text_mentions.clone();
        let mut writes: Vec<(String, Vec<u8>)> = vec![];
        let mut blocked: Vec<(&str, String)> = vec![];
        let worksheet_parts: HashSet<String> =
            self.sheets.iter().filter_map(|s| s.part.as_ref().map(|p| p.to_ascii_lowercase())).collect();
        for p in &rr.parts_changed {
            let lp = p.to_ascii_lowercase();
            if removed_set.contains(&lp) || lp.starts_with("docprops/") || lp == wb_part.to_ascii_lowercase() {
                continue;
            }
            let x = scratch.pkg.read(p)?.unwrap_or_default();
            let sheet_name = self.sheets.iter().find(|s| s.part.as_deref().is_some_and(|q| q.eq_ignore_ascii_case(p)));
            if worksheet_parts.contains(&lp) {
                let sname = sheet_name.map(|s| s.name.clone()).unwrap_or_default();
                let mut cells = vec![];
                let fixed = rewrite_texts(&x, &[b"f"], |c, t| {
                    let n = to_ref_error(t)?;
                    if let Some(at) = c.cell {
                        cells.push(format!("{}!{}", crate::sheets::quote_sheet_name(&sname), at.to_a1()));
                    }
                    Some(n)
                })?
                .unwrap_or_else(|| x.clone());
                if memchr::memmem::find(&fixed, SENTINEL.as_bytes()).is_some() {
                    let q = crate::sheets::quote_sheet_name(&sname);
                    let uses = sentinel_uses(&fixed);
                    if uses.is_empty() {
                        blocked.push(("conditional formats, validation, hyperlinks or controls on sheet", sname));
                    }
                    for (kind, at) in uses {
                        blocked.push((kind, if at.is_empty() { q.clone() } else { format!("{q}!{at}") }));
                    }
                } else if !cells.is_empty() {
                    rep.ref_errors.extend(cells);
                    writes.push((p.clone(), fixed));
                }
            } else {
                let what = if lp.contains("/charts/") {
                    "chart"
                } else if lp.contains("pivotcache") {
                    "pivot table source"
                } else if lp.contains("/tables/") {
                    "table formula"
                } else if lp.contains("drawing") {
                    "drawing link (shape hyperlink or text)"
                } else {
                    "other part"
                };
                blocked.push((what, p.clone()));
            }
        }
        // workbook.xml: defined names that refer to the sheet.
        let swb = scratch.pkg.read(&wb_part)?.unwrap_or_default();
        let mut wb_names_to_ref = vec![];
        {
            let mut tz = Tokenizer::new(&swb);
            while let Some(t) = tz.next_tok()? {
                if t.kind == TokKind::Start && t.local(&swb) == b"definedName" {
                    let lsid =
                        t.attr(&swb, b"localSheetId").and_then(|v| std::str::from_utf8(v).ok()?.parse::<usize>().ok());
                    let n = t.attr(&swb, b"name").map(|v| unescape(v).into_owned()).unwrap_or_default();
                    let text = crate::xml::collect_text(&mut tz, &swb, &[])?;
                    if lsid == Some(si) {
                        rep.names_removed.push(n);
                    } else if text.contains(SENTINEL) {
                        wb_names_to_ref.push(n);
                    }
                }
            }
        }
        if !blocked.is_empty() {
            let mut kinds: Vec<&str> = blocked.iter().map(|(k, _)| *k).collect();
            kinds.dedup();
            kinds.sort();
            kinds.dedup();
            let groups: Vec<String> = kinds
                .iter()
                .map(|k| {
                    let all: Vec<&String> = blocked.iter().filter(|(x, _)| x == k).map(|(_, p)| p).collect();
                    let mut ex: Vec<String> = all.iter().take(3).map(|p| p.to_string()).collect();
                    if all.len() > 3 {
                        ex.push(format!("…{} more", all.len() - 3));
                    }
                    format!("{k} ({})", ex.join(", "))
                })
                .collect();
            return Err(Error::Refused(format!(
                "sheet {:?} is used by: {}. Deleting it would break them; change or remove those first (or delete the sheet in Excel)",
                info.name,
                groups.join("; ")
            )));
        }
        if !force && (!rep.ref_errors.is_empty() || !wb_names_to_ref.is_empty()) {
            let mut l: Vec<String> = rep.ref_errors.iter().take(10).cloned().collect();
            if rep.ref_errors.len() > 10 {
                l.push(format!("…{} more", rep.ref_errors.len() - 10));
            }
            l.extend(wb_names_to_ref.iter().map(|n| format!("name {n}")));
            return Err(Error::Refused(format!(
                "{} formula(s) refer to sheet {:?}: {}. Deleting it turns those references into #REF! (Excel does the same); pass --force (MCP: force=true) to do that, or change the formulas first",
                rep.ref_errors.len() + wb_names_to_ref.len(),
                info.name,
                l.join(", ")
            )));
        }
        rep.ref_errors.extend(wb_names_to_ref.iter().map(|n| format!("name {n}")));

        // New workbook.xml: drop the <sheet>, the sheet's own names; shift localSheetId,
        // activeTab, firstSheet; names that referred to it get #REF!.
        let mut sp: Vec<(usize, usize, Vec<u8>)> = vec![];
        {
            let mut tz = Tokenizer::new(&swb);
            let mut k = 0usize;
            while let Some(t) = tz.next_tok()? {
                if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
                    continue;
                }
                match t.local(&swb) {
                    b"sheet" => {
                        if k == si {
                            sp.push((t.start, t.end, vec![]));
                        }
                        k += 1;
                    }
                    b"definedName" => {
                        let lsid = t
                            .attr(&swb, b"localSheetId")
                            .and_then(|v| std::str::from_utf8(v).ok()?.parse::<usize>().ok());
                        let start = t.start;
                        let end = if t.kind == TokKind::Start {
                            tz.skip_to_end()?;
                            tz.position()
                        } else {
                            t.end
                        };
                        if lsid == Some(si) {
                            sp.push((start, end, vec![]));
                            continue;
                        }
                        let el = &swb[start..end];
                        let mut new_el = String::from_utf8_lossy(el).into_owned();
                        if let Some(l) = lsid.filter(|l| *l > si) {
                            new_el = new_el.replacen(
                                &format!("localSheetId=\"{l}\""),
                                &format!("localSheetId=\"{}\"", l - 1),
                                1,
                            );
                        }
                        if new_el.contains(SENTINEL) {
                            new_el = new_el
                                .replace(&format!("{SENTINEL}!"), "#REF!")
                                .replace(&format!("&apos;{SENTINEL}&apos;!"), "#REF!");
                        }
                        if new_el.as_bytes() != el {
                            sp.push((start, end, new_el.into_bytes()));
                        }
                    }
                    b"workbookView" => {
                        for key in [b"activeTab".as_slice(), b"firstSheet".as_slice()] {
                            if let Some(v) = t.attr(&swb, key) {
                                if let Some(n) = std::str::from_utf8(v).ok().and_then(|x| x.parse::<usize>().ok()) {
                                    if n >= si && n > 0 {
                                        let o = offset_in(&swb, v);
                                        sp.push((o, o + v.len(), (n - 1).to_string().into_bytes()));
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let new_wb = apply_splices(&swb, sp);
        // The <definedNames> element must not be left empty.
        let new_wb = drop_empty(&new_wb, b"definedNames");
        if memchr::memmem::find(&new_wb, SENTINEL.as_bytes()).is_some() {
            return Err(Error::Refused(format!(
                "workbook.xml refers to sheet {:?} in a way that cannot be updated safely",
                info.name
            )));
        }

        // Apply.
        self.pkg.write(&wb_part, new_wb);
        for (p, x) in writes {
            self.pkg.write(&p, x);
        }
        let wrx = self.pkg.read(&rels_path_for(&wb_part))?.unwrap_or_default();
        self.pkg.write(&rels_path_for(&wb_part), rels::remove_spans(&wrx, &[sheet_rel.span]));
        let mut ct = self.pkg.read("[Content_Types].xml")?.unwrap_or_default();
        let names = self.pkg.part_names();
        for p in &removed {
            let actual = names.iter().find(|n| n.eq_ignore_ascii_case(p)).cloned().unwrap_or(p.clone());
            if let Some(sp) = rels::find_override(&ct, &actual)? {
                ct = rels::remove_spans(&ct, &[sp]);
            }
            self.pkg.remove(&actual);
            let rp = rels_path_for(&actual);
            if self.pkg.read(&rp)?.is_some() {
                self.pkg.remove(&rp);
            }
            rep.parts_removed.push(actual);
        }
        self.pkg.write("[Content_Types].xml", ct);
        self.sheets.remove(si);
        self.loaded.clear();
        self.tables = None;
        self.dirty.clear();
        // Sheet ids in the calc chain are now stale; Excel rebuilds it.
        self.formulas_touched = true;
        if !rep.ref_errors.is_empty() {
            self.any_edit = true;
        }
        self.notes.push(format!(
            "sheet {:?} deleted with {} part(s){}",
            info.name,
            rep.parts_removed.len(),
            if rep.ref_errors.is_empty() {
                String::new()
            } else {
                format!("; {} reference(s) to it are now #REF!", rep.ref_errors.len())
            }
        ));
        Ok(rep)
    }
}

/// Remove `<local>…</local>` if it has no child elements left.
pub(crate) fn drop_empty(xml: &[u8], local: &[u8]) -> Vec<u8> {
    let mut tz = Tokenizer::new(xml);
    while let Ok(Some(t)) = tz.next_tok() {
        if t.local(xml) == local {
            match t.kind {
                TokKind::Empty => return [&xml[..t.start], &xml[t.end..]].concat(),
                TokKind::Start => {
                    let s0 = t.start;
                    let mut inner = Tokenizer::at(xml, t.end);
                    while let Ok(Some(u)) = inner.next_tok() {
                        match u.kind {
                            TokKind::Start | TokKind::Empty => return xml.to_vec(),
                            TokKind::End => return [&xml[..s0], &xml[u.end..]].concat(),
                            _ => {}
                        }
                    }
                    return xml.to_vec();
                }
                _ => {}
            }
        }
    }
    xml.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CellValue;

    fn book() -> Workbook {
        let mut wb = Workbook::new(&["Summary", "Data", "Notes"]).unwrap();
        wb.set_value("Data", "A1", CellValue::Number(5.0)).unwrap();
        wb.set_formula("Summary", "A1", "Data!A1*2").unwrap();
        wb.set_formula("Summary", "A2", "SUM('Data'!A1:A9)+Notes!B2").unwrap();
        Workbook::open(wb.save().unwrap()).unwrap()
    }

    #[test]
    fn unreferenced_sheet_is_deleted_with_its_parts() {
        let mut wb = book();
        let r = wb.delete_sheet("Notes", false);
        // Summary!A2 refers to Notes.
        assert!(r.is_err());
        let mut wb = Workbook::new(&["A", "B"]).unwrap();
        let r = wb.delete_sheet("B", false).unwrap();
        assert_eq!(r.parts_removed, vec!["xl/worksheets/sheet2.xml"]);
        let out = wb.save().unwrap();
        let w2 = Workbook::open(out).unwrap();
        assert_eq!(w2.sheet_names(), vec!["A"]);
        assert!(!w2.part_names().iter().any(|p| p.contains("sheet2")));
    }

    #[test]
    fn force_turns_references_into_ref_errors() {
        let mut wb = book();
        let e = wb.delete_sheet("Data", false).unwrap_err().to_string();
        assert!(e.contains("Summary!A1") && e.contains("#REF!"), "{e}");
        let r = wb.delete_sheet("Data", true).unwrap();
        assert_eq!(r.ref_errors.len(), 2, "{:?}", r.ref_errors);
        let out = wb.save().unwrap();
        let mut w2 = Workbook::open(out).unwrap();
        assert_eq!(w2.sheet_names(), vec!["Summary", "Notes"]);
        assert_eq!(w2.get_cell("Summary", "A1").unwrap().formula.as_deref(), Some("#REF!A1*2"));
        assert_eq!(w2.get_cell("Summary", "A2").unwrap().formula.as_deref(), Some("SUM(#REF!A1:A9)+Notes!B2"));
    }

    #[test]
    fn last_visible_sheet_is_kept() {
        let mut wb = Workbook::new(&["Only"]).unwrap();
        assert!(wb.delete_sheet("Only", true).is_err());
    }
}
