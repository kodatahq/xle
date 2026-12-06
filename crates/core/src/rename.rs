//! Renaming a sheet, with every reference to it rewritten the way Excel does:
//! formulas on all sheets (cells, conditional formats, validations, x14
//! extensions, sparklines), defined names and print areas, table column
//! formulas, chart series and titles, pivot cache sources, internal
//! hyperlinks, form-control links, drawing text links, query parameters and the sheet list in
//! `docProps/app.xml`. Text inside formulas (`INDIRECT("Old!A1")`) and VBA
//! code are not references; Excel leaves them alone too, and the report lists
//! them. If any other part still names the old sheet afterwards, the rename is
//! refused before anything is written.

use crate::error::{Error, Result};
use crate::refs::{mentions_sheet_in_text, rename_sheet as rename_in};
use crate::rels::{parse_rels, rels_path_for, resolve_target};
use crate::sheets::validate_sheet_name;
use crate::structure::{apply_splices, offset_in, rewrite_texts};
use crate::workbook::{SheetKind, Workbook};
use crate::xml::{escape, unescape, TokKind, Tokenizer};

/// What a rename changed, for reports.
#[derive(Debug, Default, Clone)]
pub struct RenameReport {
    pub old: String,
    pub new: String,
    pub parts_changed: Vec<String>,
    pub references_updated: usize,
    /// Formula cells that mention the old name inside a text literal.
    pub text_mentions: Vec<String>,
    pub notes: Vec<String>,
}

/// Rewrite attribute values named in `attrs` (on any element, or only on
/// `only` elements) with `f`. Returns None if nothing changed.
fn rewrite_attrs(
    xml: &[u8],
    attrs: &[&[u8]],
    only: Option<&[&[u8]]>,
    mut f: impl FnMut(&str) -> Option<String>,
) -> Result<Option<Vec<u8>>> {
    let mut tz = Tokenizer::new(xml);
    let mut sp = vec![];
    while let Some(t) = tz.next_tok()? {
        if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
            continue;
        }
        if let Some(o) = only {
            if !o.contains(&t.local(xml)) {
                continue;
            }
        }
        for (k, v) in t.attrs(xml) {
            if !attrs.contains(&crate::xml::local_name(k)) {
                continue;
            }
            let old = unescape(v);
            if let Some(n) = f(&old) {
                if n != old {
                    let o = offset_in(xml, v);
                    let single = o > 0 && xml[o - 1] == b'\'';
                    let mut e = escape(&n).into_owned();
                    if single {
                        e = e.replace('\'', "&apos;");
                    }
                    sp.push((o, o + v.len(), e.into_bytes()));
                }
            }
        }
    }
    Ok((!sp.is_empty()).then(|| apply_splices(xml, sp)))
}

/// Quick pre-check: can raw XML text `text_lower` (lower-cased) name sheet `lo`
/// at all? In the XML a name is escaped (`R&amp;D`) and, in a formula, its
/// apostrophes are doubled (`'It''s'!A1`), so look for its longest run of
/// characters that are written the same in every form.
fn may_name(text_lower: &str, lo: &str) -> bool {
    let key = lo.split(['\'', '&', '<', '>', '"']).max_by_key(|s| s.len()).unwrap_or("");
    key.is_empty() || text_lower.contains(key)
}

/// Does `xml` (lower-cased text) still name sheet `lo` as a reference prefix?
fn still_mentions(text_lower: &str, lo: &str) -> bool {
    let esc = escape(lo).into_owned();
    if esc != lo && still_mentions_raw(text_lower, &esc) {
        return true;
    }
    still_mentions_raw(text_lower, lo)
}

fn still_mentions_raw(text_lower: &str, lo: &str) -> bool {
    let pats = [
        format!("'{}'!", lo.replace('\'', "''")),
        format!("&apos;{}&apos;!", lo.replace('\'', "''")),
        format!("&apos;{}&apos;!", lo.replace('\'', "&apos;&apos;")),
    ];
    if pats.iter().any(|p| text_lower.contains(p.as_str())) {
        return true;
    }
    let plain = format!("{lo}!");
    let b = text_lower.as_bytes();
    for (i, _) in text_lower.match_indices(plain.as_str()) {
        let prev = if i == 0 { None } else { Some(b[i - 1]) };
        let ident =
            |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'.' || c == b'\\' || c >= 0x80 || c == b'\'';
        if !prev.is_some_and(ident) {
            return true;
        }
    }
    false
}

impl Workbook {
    /// Rename sheet `old` to `new`, rewriting every reference to it.
    pub fn rename_sheet(&mut self, old: &str, new: &str) -> Result<RenameReport> {
        self.flush()?;
        let si = self.sheet_idx(old)?;
        let old_name = self.sheets[si].name.clone();
        let new = new.trim();
        validate_sheet_name(new)?;
        if new == old_name {
            return Err(Error::Refused(format!("the sheet is already named {new:?}")));
        }
        if let Some(s) = self.sheets.iter().enumerate().find(|(i, s)| *i != si && s.name.eq_ignore_ascii_case(new)) {
            return Err(Error::Refused(format!("a sheet named {:?} already exists", s.1.name)));
        }
        let mut rep = RenameReport { old: old_name.clone(), new: new.to_string(), ..Default::default() };
        let n_refs = std::cell::Cell::new(0usize);
        let rename = |t: &str| -> Option<String> {
            let r = rename_in(t, &old_name, new);
            if r.is_some() {
                n_refs.set(n_refs.get() + 1);
            }
            r
        };
        let mut writes: Vec<(String, Vec<u8>)> = vec![];
        let mut handled: std::collections::HashSet<String> = std::collections::HashSet::new();

        // workbook.xml: the <sheet> element, defined names, extension formulas.
        let wb_part = self.wb_part.clone();
        let wbx = self.pkg.read(&wb_part)?.unwrap_or_default();
        let mut sp = vec![];
        {
            let mut tz = Tokenizer::new(&wbx);
            let mut k = 0usize;
            while let Some(t) = tz.next_tok()? {
                if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&wbx) == b"sheet" {
                    if k == si {
                        let v = t.attr(&wbx, b"name").ok_or_else(|| Error::Xml("<sheet> without name".into()))?;
                        if unescape(v) != old_name {
                            return Err(Error::Xml("sheet list out of step with workbook.xml".into()));
                        }
                        let o = offset_in(&wbx, v);
                        let single = o > 0 && wbx[o - 1] == b'\'';
                        let mut e = escape(new).into_owned();
                        if single {
                            e = e.replace('\'', "&apos;");
                        }
                        sp.push((o, o + v.len(), e.into_bytes()));
                    }
                    k += 1;
                }
            }
        }
        let mut wbx2 = apply_splices(&wbx, sp);
        if let Some(x) = rewrite_texts(&wbx2, &[b"definedName", b"f"], |_, t| rename(t))? {
            wbx2 = x;
        }
        writes.push((wb_part.clone(), wbx2));
        handled.insert(wb_part.clone());

        // Worksheets: formulas, CF/DV formulas (x14 too), hyperlink locations, control links.
        let mut text_mentions = vec![];
        for (i, s) in self.sheets.clone().iter().enumerate() {
            let Some(p) = &s.part else { continue };
            handled.insert(p.clone());
            if s.kind != SheetKind::Worksheet {
                continue;
            }
            let Some(x) = self.pkg.read(p)? else { continue };
            if !may_name(&String::from_utf8_lossy(&x).to_lowercase(), &old_name.to_lowercase()) {
                continue;
            }
            let mut cur = x.clone();
            let mut mentions = vec![];
            if let Some(nx) = rewrite_texts(&cur, &[b"f", b"formula", b"formula1", b"formula2"], |c, t| {
                if mentions_sheet_in_text(t, &old_name) {
                    if let Some(at) = c.cell {
                        mentions.push(format!("{}!{}", crate::sheets::quote_sheet_name(&s.name), at.to_a1()));
                    }
                }
                rename(t)
            })? {
                cur = nx;
            }
            text_mentions.extend(mentions.into_iter().map(|m| (i, m)));
            if let Some(nx) = rewrite_attrs(&cur, &[b"location", b"linkedCell", b"listFillRange"], None, |t| rename(t))?
            {
                cur = nx;
            }
            if cur != x {
                writes.push((p.clone(), cur));
            }
        }
        // Parts hanging off sheets: tables, drawings (and their rels), VML, control properties.
        for s in self.sheets.clone() {
            let Some(p) = &s.part else { continue };
            let rels = parse_rels(&self.pkg.read(&rels_path_for(p))?.unwrap_or_default())?;
            for r in rels.iter().filter(|r| !r.external) {
                let tp = resolve_target(p, &r.target);
                if handled.contains(&tp) {
                    continue;
                }
                let ty = r.rel_type.rsplit('/').next().unwrap_or("");
                let Some(x) = self.pkg.read(&tp)? else { continue };
                let new_x = match ty {
                    "table" => rewrite_texts(&x, &[b"calculatedColumnFormula", b"totalsRowFormula"], |_, t| rename(t))?,
                    "vmlDrawing" => rewrite_texts(
                        &x,
                        &[b"FmlaLink", b"FmlaRange", b"FmlaTxbx", b"FmlaPict", b"FmlaGroup"],
                        |_, t| rename(t),
                    )?,
                    "ctrlProp" => {
                        rewrite_attrs(&x, &[b"fmlaLink", b"fmlaRange", b"fmlaTxbx", b"fmlaGroup"], None, |t| rename(t))?
                    }
                    "drawing" => {
                        let d = rewrite_attrs(&x, &[b"textlink"], None, |t| rename(t))?;
                        // Internal hyperlinks on shapes: rels with Target="#Old!A1".
                        let rp = rels_path_for(&tp);
                        if let Some(rx) = self.pkg.read(&rp)? {
                            if let Some(nrx) = rewrite_attrs(&rx, &[b"Target"], Some(&[b"Relationship"]), |t| {
                                t.strip_prefix('#').and_then(&rename).map(|n| format!("#{n}"))
                            })? {
                                writes.push((rp.clone(), nrx));
                            }
                            handled.insert(rp);
                        }
                        d
                    }
                    _ => None,
                };
                // Only parts of a kind handled above are exempt from the leftover check.
                if matches!(ty, "table" | "vmlDrawing" | "ctrlProp" | "drawing") {
                    handled.insert(tp.clone());
                }
                if let Some(n) = new_x {
                    writes.push((tp, n));
                }
            }
        }
        // Charts anywhere (series, titles, pivot chart sources), pivot caches, app.xml.
        for p in self.pkg.part_names() {
            let l = p.to_ascii_lowercase();
            if l.starts_with("xl/charts/") && l.ends_with(".xml") && !l.contains("/_rels/") {
                let Some(x) = self.pkg.read(&p)? else { continue };
                let mut cur = x.clone();
                if let Some(n) = rewrite_texts(&cur, &[b"f"], |_, t| rename(t))? {
                    cur = n;
                }
                // <c:pivotSource><c:name>[Book.xlsx]Old!PivotTable1</c:name>
                if let Some(n) = rewrite_texts(&cur, &[b"name"], |_, t| {
                    let (head, rest) = t.split_at(t.rfind(']').map(|i| i + 1)?);
                    rename(rest).map(|r| format!("{head}{r}"))
                })? {
                    cur = n;
                }
                handled.insert(p.clone());
                if cur != x {
                    writes.push((p, cur));
                }
            } else if l.contains("pivotcachedefinition") && l.ends_with(".xml") && !l.contains("/_rels/") {
                let Some(x) = self.pkg.read(&p)? else { continue };
                handled.insert(p.clone());
                let on = old_name.clone();
                if let Some(n) = rewrite_attrs(&x, &[b"sheet"], Some(&[b"worksheetSource"]), |t| {
                    t.eq_ignore_ascii_case(&on).then(|| new.to_string())
                })? {
                    n_refs.set(n_refs.get() + 1);
                    writes.push((p, n));
                }
            } else if l.ends_with("connections.xml") {
                // Query parameters read from cells: <parameter cell="'Old'!$B$5"/>.
                let Some(x) = self.pkg.read(&p)? else { continue };
                handled.insert(p.clone());
                if let Some(n) = rewrite_attrs(&x, &[b"cell"], Some(&[b"parameter"]), |t| rename(t))? {
                    writes.push((p, n));
                }
            } else if l == "docprops/app.xml" {
                let Some(x) = self.pkg.read(&p)? else { continue };
                handled.insert(p.clone());
                let on = old_name.clone();
                if let Some(n) = rewrite_texts(&x, &[b"lpstr"], |_, t| {
                    if t == on {
                        Some(new.to_string())
                    } else {
                        rename_in(t, &on, new)
                    }
                })? {
                    writes.push((p, n));
                }
            }
        }
        rep.references_updated = n_refs.get();

        // Catch-all: nothing we did not handle may still name the old sheet.
        let lo = old_name.to_lowercase();
        let pending: std::collections::HashMap<&str, &Vec<u8>> = writes.iter().map(|(p, x)| (p.as_str(), x)).collect();
        let mut leftovers = vec![];
        for p in self.pkg.part_names() {
            let l = p.to_ascii_lowercase();
            let skip = handled.contains(&p)
                || !(l.ends_with(".xml") || l.ends_with(".vml") || l.ends_with(".rels"))
                || l.contains("sharedstrings")
                || l.contains("comments")
                || l.contains("persons/")
                || l.starts_with("customxml/")
                || l == "docprops/core.xml";
            if skip {
                continue;
            }
            let x = match pending.get(p.as_str()) {
                Some(x) => (*x).clone(),
                None => self.pkg.read(&p)?.unwrap_or_default(),
            };
            if still_mentions(&String::from_utf8_lossy(&x).to_lowercase(), &lo) {
                leftovers.push(p);
            }
        }
        if !leftovers.is_empty() {
            return Err(Error::Refused(format!(
                "{} still refer to sheet {:?} in a way this tool does not rewrite; rename the sheet in Excel",
                leftovers.join(", "),
                old_name
            )));
        }

        // Commit.
        for (p, x) in writes {
            rep.parts_changed.push(p.clone());
            self.pkg.write(&p, x);
        }
        self.sheets[si].name = new.to_string();
        self.loaded.clear();
        self.tables = None;
        rep.text_mentions = text_mentions.into_iter().map(|(_, m)| m).collect();
        rep.notes.push(format!(
            "sheet {:?} renamed to {:?}; {} reference(s) updated in {} part(s)",
            old_name,
            new,
            rep.references_updated,
            rep.parts_changed.len()
        ));
        if !rep.text_mentions.is_empty() {
            let mut l = rep.text_mentions.clone();
            let more = l.len().saturating_sub(10);
            l.truncate(10);
            rep.notes.push(format!(
                "{} formula(s) name {:?} inside text, e.g. INDIRECT(\"{}!A1\"); Excel does not update text, so they were left as they are: {}{}",
                rep.text_mentions.len(),
                old_name,
                old_name,
                l.join(", "),
                if more > 0 { format!(" and {more} more") } else { String::new() }
            ));
        }
        if self.pkg.part_names().iter().any(|p| p.to_ascii_lowercase().ends_with("vbaproject.bin")) {
            rep.notes.push(format!(
                "the workbook has macros: VBA code that refers to the sheet by its tab name (Worksheets(\"{old_name}\")) is not updated, as in Excel"
            ));
        }
        self.notes.extend(rep.notes.iter().cloned());
        Ok(rep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formula_prefixes() {
        let r = |f: &str, o: &str, n: &str| rename_in(f, o, n);
        assert_eq!(r("Data!A1+data!B2", "Data", "Sales 2024").unwrap(), "'Sales 2024'!A1+'Sales 2024'!B2");
        assert_eq!(r("'Old Name'!A1:B2*2", "old name", "New").unwrap(), "New!A1:B2*2");
        assert_eq!(r("SUM(Jan:Mar!B2)", "Mar", "March").unwrap(), "SUM(Jan:March!B2)");
        assert_eq!(r("SUM(Jan:Mar!B2)", "Jan", "Q1 Jan").unwrap(), "SUM('Q1 Jan:Mar'!B2)");
        assert_eq!(r("Data!Rate*2", "Data", "D2").unwrap(), "'D2'!Rate*2");
        assert_eq!(r("Data!#REF!", "Data", "X").unwrap(), "X!#REF!");
        assert_eq!(r("MyData!A1", "Data", "X"), None);
        assert_eq!(r("INDIRECT(\"Data!A1\")", "Data", "X"), None);
        assert_eq!(r("[1]Data!A1", "Data", "X"), None);
        assert_eq!(r("'It''s'!A1", "It's", "Its").unwrap(), "Its!A1");
        assert_eq!(r("Data!A1", "Data", "It's").unwrap(), "'It''s'!A1");
        assert_eq!(r("Sales[Amount]+Data!A1", "Data", "X").unwrap(), "Sales[Amount]+X!A1");
        assert!(mentions_sheet_in_text("INDIRECT(\"'Data'!A\"&B1)", "data"));
        assert!(!mentions_sheet_in_text("Data!A1", "Data"));
    }
    #[test]
    fn leftover_detection() {
        assert!(still_mentions("<x a=\"data!a1\"/>", "data"));
        assert!(!still_mentions("<x a=\"mydata!a1\"/>", "data"));
        assert!(still_mentions("<x>&apos;my data&apos;!a1</x>", "my data"));
    }
}
