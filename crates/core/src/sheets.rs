//! Adding and copying worksheets. New parts are added; existing parts change
//! only where the new sheet must be registered (`workbook.xml`, its rels,
//! `[Content_Types].xml`) and, when it is inserted before other sheets, where
//! sheet positions are stored (`localSheetId`, `activeTab`, `firstSheet`).

use crate::error::{Error, Result};
use crate::rels::{parse_rels, rels_path_for, resolve_target};
use crate::structure::{apply_splices, offset_in, splice};
use crate::workbook::{SheetInfo, SheetKind, Workbook};
use crate::xml::{escape, prefix_of, unescape, TokKind, Tokenizer};

const CT_WORKSHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const REL_WORKSHEET_T: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";

/// Check a sheet name the way Excel does.
pub fn validate_sheet_name(name: &str) -> Result<()> {
    let bad = |why: &str| Err(Error::Refused(format!("invalid sheet name {name:?}: {why}")));
    if name.trim().is_empty() {
        return bad("empty");
    }
    if name.chars().count() > 31 {
        return bad("longer than 31 characters");
    }
    if let Some(c) = name.chars().find(|c| matches!(c, ':' | '\\' | '/' | '?' | '*' | '[' | ']')) {
        return bad(&format!("contains {c:?}"));
    }
    if name.starts_with('\'') || name.ends_with('\'') {
        return bad("starts or ends with an apostrophe");
    }
    if name.eq_ignore_ascii_case("History") {
        return bad("\"History\" is reserved by Excel");
    }
    Ok(())
}

/// Relative path from the directory of `from_part` to `to_part`.
pub(crate) fn relative_path(from_part: &str, to_part: &str) -> String {
    let from_dir: Vec<&str> = match from_part.rfind('/') {
        Some(i) => from_part[..i].split('/').collect(),
        None => vec![],
    };
    let to: Vec<&str> = to_part.split('/').collect();
    let common = from_dir.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".into(); from_dir.len() - common];
    parts.extend(to[common..].iter().map(|s| s.to_string()));
    parts.join("/")
}

/// Insert a `<Relationship>` before `</Relationships>` with a fresh id.
pub(crate) fn add_relationship(
    rels_xml: Option<Vec<u8>>,
    rel_type: &str,
    target: &str,
    external: bool,
) -> Result<(Vec<u8>, String)> {
    let xml = rels_xml.unwrap_or_else(|| {
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#
            .to_vec()
    });
    let rs = parse_rels(&xml)?;
    let mut n = rs.len() + 1;
    while rs.iter().any(|r| r.id == format!("rId{n}")) {
        n += 1;
    }
    let id = format!("rId{n}");
    let mode = if external { r#" TargetMode="External""# } else { "" };
    let el = format!(r#"<Relationship Id="{id}" Type="{}" Target="{}"{mode}/>"#, escape(rel_type), escape(target));
    let pos = memchr::memmem::rfind(&xml, b"</Relationships>")
        .ok_or_else(|| Error::Xml("rels part without </Relationships>".into()))?;
    Ok((splice(&xml, pos, pos, el.as_bytes()), id))
}

/// Make sure `[Content_Types].xml` declares `part` (Override unless a Default covers its extension).
pub(crate) fn ensure_content_type(ct: &[u8], part: &str, content_type: &str) -> Result<Option<Vec<u8>>> {
    let ext = part.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let mut tz = Tokenizer::new(ct);
    let mut default_ok = false;
    while let Some(t) = tz.next_tok()? {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) {
            match t.local(ct) {
                b"Override"
                    if t.attr(ct, b"PartName")
                        .is_some_and(|v| unescape(v).eq_ignore_ascii_case(&format!("/{part}"))) =>
                {
                    return Ok(None)
                }
                b"Default"
                    if t.attr(ct, b"Extension").is_some_and(|v| unescape(v).eq_ignore_ascii_case(&ext))
                        && t.attr(ct, b"ContentType").is_some_and(|v| unescape(v) == content_type) =>
                {
                    default_ok = true
                }
                _ => {}
            }
        }
    }
    if default_ok {
        return Ok(None);
    }
    let pos = memchr::memmem::rfind(ct, b"</Types>")
        .ok_or_else(|| Error::Xml("[Content_Types].xml without </Types>".into()))?;
    let el = format!(r#"<Override PartName="/{}" ContentType="{}"/>"#, escape(part), escape(content_type));
    Ok(Some(splice(ct, pos, pos, el.as_bytes())))
}

/// Content type of `part` per `[Content_Types].xml`.
fn content_type_of(ct: &[u8], part: &str) -> Option<String> {
    let ext = part.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let mut tz = Tokenizer::new(ct);
    let mut def = None;
    while let Ok(Some(t)) = tz.next_tok() {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) {
            match t.local(ct) {
                b"Override"
                    if t.attr(ct, b"PartName")
                        .is_some_and(|v| unescape(v).eq_ignore_ascii_case(&format!("/{part}"))) =>
                {
                    return t.attr(ct, b"ContentType").map(|v| unescape(v).into_owned())
                }
                b"Default" if t.attr(ct, b"Extension").is_some_and(|v| unescape(v).eq_ignore_ascii_case(&ext)) => {
                    def = t.attr(ct, b"ContentType").map(|v| unescape(v).into_owned())
                }
                _ => {}
            }
        }
    }
    def
}

/// Quote a sheet name for use in a formula.
pub fn quote_sheet_name(name: &str) -> String {
    let plain = name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '.')
        && crate::refs::parse_area(name).is_none()
        && !(name.len() >= 2
            && name.as_bytes()[0].is_ascii_alphabetic()
            && name[1..].chars().all(|c| c.is_ascii_digit()));
    if plain {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

/// Point references qualified with sheet `from` at sheet `to` instead.
pub fn retarget_sheet(formula: &str, from: &str, to: &str) -> Option<String> {
    let toks = crate::refs::refs(formula);
    let mut out = String::new();
    let mut last = 0;
    let mut changed = false;
    for t in toks {
        if t.multi_or_external || !t.sheet.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(from)) {
            continue;
        }
        out.push_str(&formula[last..t.start]);
        out.push_str(&quote_sheet_name(to));
        out.push('!');
        last = t.area_start;
        changed = true;
    }
    if !changed {
        return None;
    }
    out.push_str(&formula[last..]);
    Some(out)
}

impl Workbook {
    fn unused_part(&self, dir: &str, stem: &str, ext: &str) -> String {
        let names: std::collections::HashSet<String> =
            self.pkg.part_names().iter().map(|n| n.to_ascii_lowercase()).collect();
        let mut n = 1;
        loop {
            let p = format!("{dir}/{stem}{n}.{ext}");
            if !names.contains(&p.to_ascii_lowercase()) {
                return p;
            }
            n += 1;
        }
    }

    /// Add an empty worksheet named `name` at `position` (0-based; `None`
    /// appends). Returns the new sheet's index.
    pub fn add_sheet(&mut self, name: &str, position: Option<usize>) -> Result<usize> {
        let ns = self.workbook_namespaces()?;
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<worksheet xmlns=\"{}\" xmlns:r=\"{}\"><dimension ref=\"A1\"/><sheetViews><sheetView workbookViewId=\"0\"/></sheetViews><sheetFormatPr defaultRowHeight=\"15\"/><sheetData/><pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\" header=\"0.3\" footer=\"0.3\"/></worksheet>",
            escape(&ns.0),
            escape(&ns.1)
        );
        let i = self.insert_sheet(name, position, xml.into_bytes(), None)?;
        self.notes.push(format!("sheet {name:?} added at position {}", i + 1));
        Ok(i)
    }

    /// Copy worksheet `source` to a new sheet `name` at `position` (`None`:
    /// right after the source). Cells, formats, merges, conditional formats,
    /// validations, print settings and sheet-scoped names are copied. Sheets
    /// with drawings (charts, images), tables, comments, pivots or controls
    /// are refused: copying those parts is not supported yet.
    pub fn copy_sheet(&mut self, source: &str, name: &str, position: Option<usize>) -> Result<usize> {
        self.flush()?;
        let si = self.sheet_idx(source)?;
        let info = self.sheets[si].clone();
        if info.kind != SheetKind::Worksheet {
            return Err(Error::NotAWorksheet(source.to_string()));
        }
        let part = info.part.clone().ok_or_else(|| Error::Package(format!("sheet {source} has no part")))?;
        let xml = self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))?;
        let rels_xml = self.pkg.read(&rels_path_for(&part))?;
        let rels = match &rels_xml {
            Some(x) => parse_rels(x)?,
            None => vec![],
        };
        let mut blocked = vec![];
        for r in &rels {
            let t = r.rel_type.rsplit('/').next().unwrap_or("");
            if !(t == "printerSettings" || (t == "hyperlink" && r.external)) {
                blocked.push(t.to_string());
            }
        }
        if !blocked.is_empty() {
            blocked.sort();
            blocked.dedup();
            return Err(Error::Refused(format!(
                "sheet {source:?} has {} which copy-sheet cannot duplicate safely yet; add a new sheet and write the cells instead, or copy the sheet in Excel",
                blocked.join(", ")
            )));
        }
        // New sheet XML: same bytes, but not selected (two selected tabs group the sheets in Excel).
        let mut sp = vec![];
        let mut tz = Tokenizer::new(&xml);
        while let Some(t) = tz.next_tok()? {
            if matches!(t.kind, TokKind::Start | TokKind::Empty) {
                match t.local(&xml) {
                    b"sheetView" => {
                        if let Some(v) = t.attr(&xml, b"tabSelected") {
                            if v == b"1" || v == b"true" {
                                let o = offset_in(&xml, v);
                                sp.push((o, o + v.len(), b"0".to_vec()));
                            }
                        }
                    }
                    b"sheetData" => break,
                    _ => {}
                }
            }
        }
        let new_xml = apply_splices(&xml, sp);
        // Copy the rels: printer settings get their own copy, hyperlinks are shared targets.
        let mut new_rels = None;
        if let Some(rx) = &rels_xml {
            let mut out = rx.clone();
            let mut sp = vec![];
            for r in rels.iter().filter(|r| r.rel_type.ends_with("/printerSettings")) {
                let src = resolve_target(&part, &r.target);
                let data = self.pkg.read(&src)?.unwrap_or_default();
                let ext = src.rsplit('.').next().unwrap_or("bin").to_string();
                let dir = src.rsplit_once('/').map(|x| x.0).unwrap_or("xl/printerSettings").to_string();
                let dst = self.unused_part(&dir, "printerSettings", &ext);
                let ct_type = self.pkg.read("[Content_Types].xml")?.and_then(|ct| content_type_of(&ct, &src));
                self.pkg.write(&dst, data);
                if let (Some(ct_type), Some(ct)) = (ct_type, self.pkg.read("[Content_Types].xml")?) {
                    if let Some(n) = ensure_content_type(&ct, &dst, &ct_type)? {
                        self.pkg.write("[Content_Types].xml", n);
                    }
                }
                // Rewrite the Target attribute of this relationship.
                let el = &rx[r.span.0..r.span.1];
                let mut tz = Tokenizer::new(el);
                if let Some(t) = tz.next_tok()? {
                    if let Some(v) = t.attr(el, b"Target") {
                        let o = r.span.0 + offset_in(el, v);
                        // Same directory as before, new file name.
                        let new_target = match r.target.rsplit_once('/') {
                            Some((d, _)) => format!("{d}/{}", dst.rsplit('/').next().unwrap()),
                            None => dst.rsplit('/').next().unwrap().to_string(),
                        };
                        sp.push((o, o + v.len(), escape(&new_target).into_owned().into_bytes()));
                    }
                }
            }
            out = apply_splices(&out, sp);
            new_rels = Some(out);
        }
        let pos = position.unwrap_or(si + 1);
        let new_idx = self.insert_sheet(name, Some(pos), new_xml, new_rels)?;
        let src_idx = if si >= new_idx { si + 1 } else { si };
        self.copy_sheet_names(src_idx, new_idx, &info.name, name)?;
        self.notes.push(format!("sheet {name:?} added as a copy of {:?}", info.name));
        Ok(new_idx)
    }

    /// Duplicate sheet-scoped defined names (print area, filter database…).
    fn copy_sheet_names(&mut self, src_idx: usize, new_idx: usize, from: &str, to: &str) -> Result<()> {
        let wb_part = self.wb_part.clone();
        let xml = self.pkg.read(&wb_part)?.unwrap_or_default();
        let mut tz = Tokenizer::new(&xml);
        let mut add = String::new();
        let mut close_pos = None;
        while let Some(t) = tz.next_tok()? {
            match t.kind {
                TokKind::Start if t.local(&xml) == b"definedName" => {
                    let lsid =
                        t.attr(&xml, b"localSheetId").and_then(|v| std::str::from_utf8(v).ok()?.parse::<usize>().ok());
                    let start = t.start;
                    let text_start = t.end;
                    let close = tz.skip_to_end()?;
                    let end = tz.position();
                    if lsid == Some(src_idx) {
                        let text = unescape(&xml[text_start..close]).into_owned();
                        let new_text = retarget_sheet(&text, from, to).unwrap_or(text);
                        let open = String::from_utf8_lossy(&xml[start..text_start]).into_owned();
                        let open = open.replacen(
                            &format!("localSheetId=\"{src_idx}\""),
                            &format!("localSheetId=\"{new_idx}\""),
                            1,
                        );
                        let close_tag = String::from_utf8_lossy(&xml[close..end]).into_owned();
                        add.push_str(&open);
                        add.push_str(&crate::xml::escape_text(&new_text));
                        add.push_str(&close_tag);
                    }
                }
                TokKind::End if t.local(&xml) == b"definedNames" => close_pos = Some(t.start),
                _ => {}
            }
        }
        if let (Some(p), false) = (close_pos, add.is_empty()) {
            self.pkg.write(&wb_part, splice(&xml, p, p, add.as_bytes()));
        }
        Ok(())
    }

    /// Default namespace and relationships namespace of the workbook (strict or transitional).
    fn workbook_namespaces(&mut self) -> Result<(String, String)> {
        let xml = self.pkg.read(&self.wb_part.clone())?.unwrap_or_default();
        let mut tz = Tokenizer::new(&xml);
        while let Some(t) = tz.next_tok()? {
            if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&xml) == b"workbook" {
                let p = prefix_of(t.qname(&xml));
                let key =
                    if p.is_empty() { b"xmlns".to_vec() } else { [b"xmlns:".as_slice(), &p[..p.len() - 1]].concat() };
                let main = t.attr(&xml, &key).map(|v| unescape(v).into_owned());
                let mut r = None;
                for (k, v) in t.attrs(&xml) {
                    let v = unescape(v);
                    if k.starts_with(b"xmlns:") && v.ends_with("/relationships") && v.contains("officeDocument") {
                        r = Some(v.into_owned());
                    }
                }
                return Ok((
                    main.unwrap_or_else(|| "http://schemas.openxmlformats.org/spreadsheetml/2006/main".into()),
                    r.unwrap_or_else(|| "http://schemas.openxmlformats.org/officeDocument/2006/relationships".into()),
                ));
            }
        }
        Err(Error::Xml("no <workbook> element".into()))
    }

    /// Register a new worksheet part with the given XML and rels.
    fn insert_sheet(
        &mut self,
        name: &str,
        position: Option<usize>,
        xml: Vec<u8>,
        rels: Option<Vec<u8>>,
    ) -> Result<usize> {
        self.flush()?;
        validate_sheet_name(name)?;
        if let Some(s) = self.sheets.iter().find(|s| s.name.eq_ignore_ascii_case(name)) {
            return Err(Error::Refused(format!("a sheet named {:?} already exists", s.name)));
        }
        let pos = position.unwrap_or(self.sheets.len()).min(self.sheets.len());
        let wb_part = self.wb_part.clone();
        let dir = match self.sheets.iter().filter_map(|s| s.part.as_deref()).find(|p| p.contains("worksheets/")) {
            Some(p) => p.rsplit_once('/').unwrap().0.to_string(),
            None => match wb_part.rsplit_once('/') {
                Some((d, _)) => format!("{d}/worksheets"),
                None => "worksheets".into(),
            },
        };
        let part = self.unused_part(&dir, "sheet", "xml");
        self.pkg.write(&part, xml);
        if let Some(r) = rels {
            self.pkg.write(&rels_path_for(&part), r);
        }
        // Content type.
        let ct = self
            .pkg
            .read("[Content_Types].xml")?
            .ok_or_else(|| Error::Package("missing [Content_Types].xml".into()))?;
        let ws_ct = self
            .sheets
            .iter()
            .filter(|s| s.kind == SheetKind::Worksheet)
            .filter_map(|s| s.part.as_deref())
            .find_map(|p| content_type_of(&ct, p))
            .unwrap_or_else(|| CT_WORKSHEET.to_string());
        if let Some(n) = ensure_content_type(&ct, &part, &ws_ct)? {
            self.pkg.write("[Content_Types].xml", n);
        }
        // Workbook relationship (same type URI as existing worksheets: strict or transitional).
        let wb_rels_path = rels_path_for(&wb_part);
        let wb_rels = self.pkg.read(&wb_rels_path)?;
        let rel_type = wb_rels
            .as_deref()
            .and_then(|x| parse_rels(x).ok())
            .and_then(|rs| rs.into_iter().find(|r| r.rel_type.ends_with("/worksheet")).map(|r| r.rel_type))
            .unwrap_or_else(|| REL_WORKSHEET_T.to_string());
        let (nr, rid) = add_relationship(wb_rels, &rel_type, &relative_path(&wb_part, &part), false)?;
        self.pkg.write(&wb_rels_path, nr);
        // <sheet> element, plus position-dependent indices.
        let wbx = self.pkg.read(&wb_part)?.unwrap_or_default();
        let mut tz = Tokenizer::new(&wbx);
        let mut sheet_tags: Vec<(usize, usize)> = vec![];
        let mut sheets_close = None;
        let mut max_id = 0u32;
        let mut el_prefix = String::new();
        let mut rid_key = "r:id".to_string();
        let mut sp: Vec<(usize, usize, Vec<u8>)> = vec![];
        while let Some(t) = tz.next_tok()? {
            match t.kind {
                TokKind::Start | TokKind::Empty => match t.local(&wbx) {
                    b"sheet" => {
                        sheet_tags.push((
                            t.start,
                            if t.kind == TokKind::Empty { t.end } else { tz.skip_to_end().map(|_| tz.position())? },
                        ));
                        el_prefix = String::from_utf8_lossy(prefix_of(t.qname(&wbx))).into_owned();
                        if let Some(id) =
                            t.attr(&wbx, b"sheetId").and_then(|v| std::str::from_utf8(v).ok()?.parse::<u32>().ok())
                        {
                            max_id = max_id.max(id);
                        }
                        for (k, _) in t.attrs(&wbx) {
                            if k.ends_with(b":id") {
                                rid_key = String::from_utf8_lossy(k).into_owned();
                            }
                        }
                    }
                    b"sheets" if t.kind == TokKind::Empty => {
                        return Err(Error::Package("workbook has an empty <sheets/>".into()));
                    }
                    b"definedName" if pos < self.sheets.len() => {
                        if let Some(v) = t.attr(&wbx, b"localSheetId") {
                            if let Some(n) = std::str::from_utf8(v).ok().and_then(|s| s.parse::<usize>().ok()) {
                                if n >= pos {
                                    let o = offset_in(&wbx, v);
                                    sp.push((o, o + v.len(), (n + 1).to_string().into_bytes()));
                                }
                            }
                        }
                    }
                    b"workbookView" if pos < self.sheets.len() => {
                        for key in [b"activeTab".as_slice(), b"firstSheet".as_slice()] {
                            if let Some(v) = t.attr(&wbx, key) {
                                if let Some(n) = std::str::from_utf8(v).ok().and_then(|s| s.parse::<usize>().ok()) {
                                    if n >= pos {
                                        let o = offset_in(&wbx, v);
                                        sp.push((o, o + v.len(), (n + 1).to_string().into_bytes()));
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                },
                TokKind::End if t.local(&wbx) == b"sheets" => sheets_close = Some(t.start),
                _ => {}
            }
        }
        let el = format!(r#"<{el_prefix}sheet name="{}" sheetId="{}" {rid_key}="{rid}"/>"#, escape(name), max_id + 1);
        let at = if pos < sheet_tags.len() {
            sheet_tags[pos].0
        } else {
            sheets_close.ok_or_else(|| Error::Xml("no </sheets>".into()))?
        };
        sp.push((at, at, el.into_bytes()));
        self.pkg.write(&wb_part, apply_splices(&wbx, sp));
        // In-memory state.
        self.sheets.insert(
            pos,
            SheetInfo { name: name.to_string(), kind: SheetKind::Worksheet, state: "visible".into(), part: Some(part) },
        );
        self.loaded.clear();
        self.tables = None;
        for d in self.dirty.iter_mut() {
            if d.0 >= pos {
                d.0 += 1;
            }
        }
        self.any_edit = true;
        Ok(pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_paths() {
        assert!(validate_sheet_name("By Region").is_ok());
        assert!(validate_sheet_name("a/b").is_err());
        assert!(validate_sheet_name(&"x".repeat(32)).is_err());
        assert!(validate_sheet_name("'x").is_err());
        assert_eq!(relative_path("xl/workbook.xml", "xl/worksheets/sheet3.xml"), "worksheets/sheet3.xml");
        assert_eq!(relative_path("xl/worksheets/sheet1.xml", "xl/printerSettings/p2.bin"), "../printerSettings/p2.bin");
        assert_eq!(quote_sheet_name("Sales"), "Sales");
        assert_eq!(quote_sheet_name("By Region"), "'By Region'");
        assert_eq!(quote_sheet_name("A1"), "'A1'");
        assert_eq!(
            retarget_sheet("'Src'!$A$1:$B$2,Other!A1", "src", "My Copy").unwrap(),
            "'My Copy'!$A$1:$B$2,Other!A1"
        );
    }
}
