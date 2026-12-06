//! New workbooks from scratch: a minimal, valid package (workbook, styles,
//! worksheets) that Excel and LibreOffice open without repair. Everything
//! else (cells, formats, layout) is added with the normal editing API, so a
//! created file goes through the same writer as an edited one.

use crate::error::{Error, Result};
use crate::sheets::validate_sheet_name;
use crate::workbook::Workbook;
use crate::xml::{escape, escape_text, unescape, TokKind, Tokenizer};
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n";

/// Default styles: Calibri 11, the two fills Excel requires, one empty border,
/// the Normal cell style.
const STYLES: &str = concat!(
    "<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
    "<fonts count=\"1\"><font><sz val=\"11\"/><color rgb=\"FF000000\"/><name val=\"Calibri\"/><family val=\"2\"/></font></fonts>",
    "<fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills>",
    "<borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>",
    "<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>",
    "<cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/></cellXfs>",
    "<cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>",
    "<dxfs count=\"0\"/>",
    "<tableStyles count=\"0\" defaultTableStyle=\"TableStyleMedium2\" defaultPivotStyle=\"PivotStyleLight16\"/>",
    "</styleSheet>"
);

fn sheet_xml(selected: bool) -> String {
    format!(
        "{HEAD}<worksheet xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_R}\"><dimension ref=\"A1\"/><sheetViews><sheetView{} workbookViewId=\"0\"/></sheetViews><sheetFormatPr defaultRowHeight=\"15\"/><sheetData/><pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\" header=\"0.3\" footer=\"0.3\"/></worksheet>",
        if selected { " tabSelected=\"1\"" } else { "" }
    )
}

/// Bytes of a new, empty workbook with the given worksheets (at least one).
pub fn blank_xlsx(sheet_names: &[&str]) -> Result<Vec<u8>> {
    if sheet_names.is_empty() {
        return Err(Error::Refused("a workbook needs at least one sheet".into()));
    }
    for (i, n) in sheet_names.iter().enumerate() {
        validate_sheet_name(n)?;
        if sheet_names[..i].iter().any(|m| m.eq_ignore_ascii_case(n)) {
            return Err(Error::Refused(format!("sheet name {n:?} is used twice (names are case-insensitive)")));
        }
    }
    let mut ct = String::from(HEAD);
    ct.push_str("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">");
    ct.push_str(
        "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>",
    );
    ct.push_str("<Default Extension=\"xml\" ContentType=\"application/xml\"/>");
    ct.push_str("<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>");
    let mut wb_rels = String::from(HEAD);
    wb_rels.push_str("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
    let mut sheets = String::new();
    for (i, n) in sheet_names.iter().enumerate() {
        let k = i + 1;
        ct.push_str(&format!(
            "<Override PartName=\"/xl/worksheets/sheet{k}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
        ));
        wb_rels.push_str(&format!(
            "<Relationship Id=\"rId{k}\" Type=\"{NS_R}/worksheet\" Target=\"worksheets/sheet{k}.xml\"/>"
        ));
        sheets.push_str(&format!("<sheet name=\"{}\" sheetId=\"{k}\" r:id=\"rId{k}\"/>", escape(n)));
    }
    let n = sheet_names.len();
    ct.push_str("<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>");
    ct.push_str("<Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>");
    ct.push_str("</Types>");
    wb_rels.push_str(&format!(
        "<Relationship Id=\"rId{}\" Type=\"{NS_R}/styles\" Target=\"styles.xml\"/></Relationships>",
        n + 1
    ));
    let workbook = format!(
        "{HEAD}<workbook xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_R}\"><bookViews><workbookView activeTab=\"0\"/></bookViews><sheets>{sheets}</sheets><calcPr calcId=\"191029\"/></workbook>"
    );
    let root_rels = format!(
        "{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{NS_R}/officeDocument\" Target=\"xl/workbook.xml\"/><Relationship Id=\"rId2\" Type=\"{NS_R}/extended-properties\" Target=\"docProps/app.xml\"/></Relationships>"
    );
    let app = format!(
        "{HEAD}<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>xle</Application></Properties>"
    );
    let mut parts: Vec<(String, String)> = vec![
        ("[Content_Types].xml".into(), ct),
        ("_rels/.rels".into(), root_rels),
        ("docProps/app.xml".into(), app),
        ("xl/workbook.xml".into(), workbook),
        ("xl/_rels/workbook.xml.rels".into(), wb_rels),
        ("xl/styles.xml".into(), format!("{HEAD}{STYLES}")),
    ];
    for i in 0..n {
        parts.push((format!("xl/worksheets/sheet{}.xml", i + 1), sheet_xml(i == 0)));
    }
    let mut w = ZipWriter::new(Cursor::new(vec![]));
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    for (name, data) in parts {
        w.start_file(name, opts)?;
        w.write_all(data.as_bytes())?;
    }
    Ok(w.finish()?.into_inner())
}

impl Workbook {
    /// A new, empty workbook with the given worksheets (see [`blank_xlsx`]).
    pub fn new(sheet_names: &[&str]) -> Result<Workbook> {
        Workbook::open(blank_xlsx(sheet_names)?)
    }

    /// Set a sheet's visibility: `visible`, `hidden` or `veryHidden`.
    pub fn set_sheet_state(&mut self, sheet: &str, state: &str) -> Result<()> {
        if !matches!(state, "visible" | "hidden" | "veryHidden") {
            return Err(Error::Refused(format!("sheet state {state:?}: use visible, hidden or veryHidden")));
        }
        self.flush()?;
        let si = self.sheet_idx(sheet)?;
        if state != "visible" && !self.sheets.iter().enumerate().any(|(i, s)| i != si && s.state == "visible") {
            return Err(Error::Refused("at least one sheet must stay visible".into()));
        }
        let wb_part = self.wb_part.clone();
        let x = self.pkg.read(&wb_part)?.unwrap_or_default();
        let mut tz = crate::xml::Tokenizer::new(&x);
        let mut k = 0;
        while let Some(t) = tz.next_tok()? {
            if matches!(t.kind, crate::xml::TokKind::Start | crate::xml::TokKind::Empty) && t.local(&x) == b"sheet" {
                if k == si {
                    // Edit the attribute in place: an existing state="…" keeps its position
                    // (visible is written as such if it was there), a new one goes at the end.
                    let el = String::from_utf8_lossy(&x[t.start..t.end]).into_owned();
                    let had = t.attr(&x, b"state").is_some();
                    let s = match (had, state) {
                        (false, "visible") => el,
                        _ => crate::visibility::set_attr(&el, "state", Some(state)),
                    };
                    let nx = crate::structure::splice(&x, t.start, t.end, s.as_bytes());
                    self.pkg.write(&wb_part, nx);
                    self.sheets[si].state = state.to_string();
                    return Ok(());
                }
                k += 1;
            }
        }
        Err(Error::Package("sheet list out of step with workbook.xml".into()))
    }

    /// Add a defined name (workbook scope, or local to sheet index `local`).
    /// `formula` is written without a leading `=`.
    pub fn add_defined_name(&mut self, name: &str, formula: &str, local: Option<usize>) -> Result<()> {
        check_defined_name(name)?;
        self.flush()?;
        let wb_part = self.wb_part.clone();
        let x = self.pkg.read(&wb_part)?.unwrap_or_default();
        let f = formula.trim().trim_start_matches('=');
        let lsid = local.map(|i| format!(" localSheetId=\"{i}\"")).unwrap_or_default();
        let el = format!("<definedName name=\"{}\"{lsid}>{}</definedName>", escape(name), escape_text(f));
        let nx = if let Some(p) = memchr::memmem::find(&x, b"</definedNames>") {
            crate::structure::splice(&x, p, p, el.as_bytes())
        } else {
            // <definedNames> goes after <sheets> (before calcPr and the rest).
            let p = memchr::memmem::find(&x, b"</sheets>")
                .map(|p| p + b"</sheets>".len())
                .ok_or_else(|| Error::Xml("workbook.xml without </sheets>".into()))?;
            crate::structure::splice(&x, p, p, format!("<definedNames>{el}</definedNames>").as_bytes())
        };
        self.pkg.write(&wb_part, nx);
        Ok(())
    }
}

impl Workbook {
    /// Defined names as stored: (name, localSheetId, formula text without `=`).
    pub fn defined_names_raw(&mut self) -> Result<Vec<(String, Option<usize>, String)>> {
        Ok(self.defined_name_spans()?.into_iter().map(|d| (d.name, d.local, d.text)).collect())
    }

    fn defined_name_spans(&mut self) -> Result<Vec<NameSpan>> {
        let wb_part = self.wb_part.clone();
        let x = self.pkg.read(&wb_part)?.unwrap_or_default();
        let mut tz = Tokenizer::new(&x);
        let mut out = vec![];
        while let Some(t) = tz.next_tok()? {
            if t.local(&x) != b"definedName" {
                continue;
            }
            let name = t.attr(&x, b"name").map(|v| unescape(v).into_owned()).unwrap_or_default();
            let local = t.attr(&x, b"localSheetId").and_then(|v| std::str::from_utf8(v).ok()?.parse::<usize>().ok());
            match t.kind {
                TokKind::Start => {
                    let text_start = t.end;
                    let close = tz.skip_to_end()?;
                    out.push(NameSpan {
                        name,
                        local,
                        text: unescape(&x[text_start..close]).into_owned(),
                        start: t.start,
                        text_range: (text_start, close),
                        end: tz.position(),
                    });
                }
                TokKind::Empty => out.push(NameSpan {
                    name,
                    local,
                    text: String::new(),
                    start: t.start,
                    text_range: (t.end, t.end),
                    end: t.end,
                }),
                _ => {}
            }
        }
        Ok(out)
    }

    /// Create a defined name, or point an existing one (same name, same scope) at `formula`.
    /// Other attributes of an existing name (comment, hidden…) are kept. Returns the old formula
    /// when the name existed.
    pub fn set_defined_name(&mut self, name: &str, formula: &str, local: Option<usize>) -> Result<Option<String>> {
        check_defined_name(name)?;
        self.flush()?;
        let f = formula.trim().trim_start_matches('=');
        if f.is_empty() {
            return Err(Error::Refused(format!("defined name {name:?} needs a formula or reference")));
        }
        let spans = self.defined_name_spans()?;
        let Some(d) = spans.into_iter().find(|d| d.name.eq_ignore_ascii_case(name) && d.local == local) else {
            self.add_defined_name(name, f, local)?;
            return Ok(None);
        };
        let wb_part = self.wb_part.clone();
        let x = self.pkg.read(&wb_part)?.unwrap_or_default();
        let nx = if d.start == d.text_range.0 || d.end == d.text_range.1 {
            // <definedName …/>: rewrite as an element with text.
            let open = String::from_utf8_lossy(&x[d.start..d.end]).into_owned();
            let open = open.trim_end_matches("/>").trim_end().to_string();
            crate::structure::splice(&x, d.start, d.end, format!("{open}>{}</definedName>", escape_text(f)).as_bytes())
        } else {
            crate::structure::splice(&x, d.text_range.0, d.text_range.1, escape_text(f).as_bytes())
        };
        self.pkg.write(&wb_part, nx);
        Ok(Some(d.text))
    }

    /// Remove a defined name (same name, same scope). Returns its formula, or None if there was
    /// no such name. An emptied `<definedNames>` is removed too.
    pub fn remove_defined_name(&mut self, name: &str, local: Option<usize>) -> Result<Option<String>> {
        self.flush()?;
        let spans = self.defined_name_spans()?;
        let Some(d) = spans.into_iter().find(|d| d.name.eq_ignore_ascii_case(name) && d.local == local) else {
            return Ok(None);
        };
        let wb_part = self.wb_part.clone();
        let x = self.pkg.read(&wb_part)?.unwrap_or_default();
        let nx = crate::structure::splice(&x, d.start, d.end, b"");
        let nx = crate::delete::drop_empty(&nx, b"definedNames");
        self.pkg.write(&wb_part, nx);
        Ok(Some(d.text))
    }
}

struct NameSpan {
    name: String,
    local: Option<usize>,
    text: String,
    start: usize,
    text_range: (usize, usize),
    end: usize,
}

/// Excel's rules for a defined name: starts with a letter, `_` or `\`; then letters, digits,
/// `_`, `.` or `\`; at most 255 characters; not a cell reference (`A1`, `XFD1048576`, `R1C1`,
/// `R`, `C`). Built-in names (`_xlnm.Print_Area`…) are allowed.
pub fn check_defined_name(name: &str) -> Result<()> {
    let bad = |why: &str| Err(Error::Refused(format!("invalid defined name {name:?}: {why}")));
    if name.is_empty() || name.chars().count() > 255 {
        return bad("1 to 255 characters");
    }
    if !name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '\\')
        || !name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '\\'))
    {
        return bad("start with a letter, _ or \\, then letters, digits, _ or . (no spaces)");
    }
    let u = name.to_ascii_uppercase();
    if crate::cellref::CellRef::parse(&u).is_ok() {
        return bad("it is a cell reference");
    }
    let rc = |s: &str| {
        let b = s.as_bytes();
        let mut i = 0;
        let mut part = |letter: u8| {
            if i < b.len() && b[i] == letter {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                true
            } else {
                false
            }
        };
        let r = part(b'R');
        let c = part(b'C');
        (r || c) && i == b.len()
    };
    if rc(&u) {
        return bad("it reads as an R1C1 reference");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CellValue;

    #[test]
    fn blank_workbook_opens_and_edits() {
        let mut wb = Workbook::new(&["Summary", "Data & Notes"]).unwrap();
        assert_eq!(wb.sheet_names(), vec!["Summary", "Data & Notes"]);
        wb.set_value("Data & Notes", "B2", CellValue::Number(3.0)).unwrap();
        wb.set_formula("Summary", "A1", "'Data & Notes'!B2*2").unwrap();
        let out = wb.save().unwrap();
        let mut w2 = Workbook::open(out).unwrap();
        assert_eq!(w2.get_cell("Data & Notes", "B2").unwrap().value, CellValue::Number(3.0));
        assert_eq!(w2.get_cell("Summary", "A1").unwrap().formula.as_deref(), Some("'Data & Notes'!B2*2"));
    }

    #[test]
    fn bad_names_are_refused() {
        assert!(blank_xlsx(&[]).is_err());
        assert!(blank_xlsx(&["A", "a"]).is_err());
        assert!(blank_xlsx(&["x/y"]).is_err());
    }

    #[test]
    fn hidden_sheets_and_names() {
        let mut wb = Workbook::new(&["A", "B"]).unwrap();
        wb.set_sheet_state("B", "hidden").unwrap();
        assert!(wb.set_sheet_state("A", "hidden").is_err());
        wb.add_defined_name("Rate", "A!$B$2", None).unwrap();
        wb.add_defined_name("_xlnm.Print_Area", "B!$A$1:$C$9", Some(1)).unwrap();
        assert!(wb.add_defined_name("1bad", "A!A1", None).is_err());
        let x = String::from_utf8(wb.read_part("xl/workbook.xml").unwrap().unwrap()).unwrap();
        assert!(x.contains(r#"<sheet name="B" sheetId="2" r:id="rId2" state="hidden"/>"#), "{x}");
        assert!(x.contains(r#"<definedNames><definedName name="Rate">A!$B$2</definedName><definedName name="_xlnm.Print_Area" localSheetId="1">B!$A$1:$C$9</definedName></definedNames><calcPr"#), "{x}");
        let w2 = Workbook::open(wb.save().unwrap()).unwrap();
        assert_eq!(w2.sheets()[1].state, "hidden");
    }

    #[test]
    fn blank_is_deterministic() {
        assert_eq!(blank_xlsx(&["S"]).unwrap(), blank_xlsx(&["S"]).unwrap());
    }
}
