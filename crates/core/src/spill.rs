//! Dynamic-array formulas: a formula whose result spills over a range, as Excel 365 stores it.
//!
//! In the file a spilling formula is an array formula (`<f t="array" ref="E4:E12">`) whose cell
//! carries `cm`, an index into the workbook's cell metadata (`xl/metadata.xml`) pointing at the
//! dynamic-array properties (`XLDAPR`, `fDynamic="1"`). Without that marker Excel reads the formula
//! as a legacy Ctrl+Shift+Enter array over the range. The other cells of the range hold the
//! results as plain cached values.
//!
//! New parts: `xl/metadata.xml` when the workbook has none (plus its relationship and content
//! type). A workbook that already has cell metadata is reused when it holds the standard
//! dynamic-array entry; otherwise the spill is refused rather than the part rewritten.

use crate::cellref::{CellRef, Range};
use crate::error::{Error, Result};
use crate::rels::{parse_rels, rels_path_for, resolve_target};
use crate::sheets::{add_relationship, ensure_content_type};
use crate::workbook::Workbook;
use crate::xml::{TokKind, Tokenizer};
use crate::CellValue;

const REL_METADATA: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sheetMetadata";
const CT_METADATA: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml";
const METADATA_XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<metadata xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:xda=\"http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray\"><metadataTypes count=\"1\"><metadataType name=\"XLDAPR\" minSupportedVersion=\"120000\" copy=\"1\" pasteAll=\"1\" pasteValues=\"1\" merge=\"1\" splitFirst=\"1\" rowColShift=\"1\" clearFormats=\"1\" clearComments=\"1\" assign=\"1\" coerce=\"1\" cellMeta=\"1\"/></metadataTypes><futureMetadata name=\"XLDAPR\" count=\"1\"><bk><extLst><ext uri=\"{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}\"><xda:dynamicArrayProperties fDynamic=\"1\" fCollapsed=\"0\"/></ext></extLst></bk></futureMetadata><cellMetadata count=\"1\"><bk><rc t=\"1\" v=\"0\"/></bk></cellMetadata></metadata>";

/// The `cm` value (1-based cell metadata record) meaning "dynamic array" in a metadata part.
pub(crate) fn dynamic_cm(xml: &[u8]) -> Result<Option<u32>> {
    let mut tz = Tokenizer::new(xml);
    let mut types: Vec<String> = vec![];
    let mut section: &[u8] = b"";
    let mut future_is_dapr = false;
    let mut future_bk: i64 = -1;
    let mut dynamic_bk: Option<i64> = None;
    let mut cell_bk: u32 = 0;
    let mut found: Option<(u32, u32, i64)> = None; // (cm, t, v) candidates
    let mut cands: Vec<(u32, u32, i64)> = vec![];
    while let Some(t) = tz.next_tok()? {
        let starts = matches!(t.kind, TokKind::Start | TokKind::Empty);
        let local = t.local(xml);
        match (starts, local) {
            (true, b"metadataType") => {
                types.push(String::from_utf8_lossy(t.attr(xml, b"name").unwrap_or_default()).into_owned())
            }
            (true, b"futureMetadata") => {
                section = b"future";
                future_is_dapr = t.attr(xml, b"name") == Some(b"XLDAPR");
                future_bk = -1;
            }
            (true, b"cellMetadata") => section = b"cell",
            (true, b"valueMetadata") => section = b"value",
            (true, b"bk") if section == b"future" => future_bk += 1,
            (true, b"bk") if section == b"cell" => cell_bk += 1,
            (true, b"dynamicArrayProperties") if section == b"future" && future_is_dapr => {
                let dynamic = matches!(t.attr(xml, b"fDynamic"), Some(b"1") | Some(b"true"));
                let collapsed = matches!(t.attr(xml, b"fCollapsed"), Some(b"1") | Some(b"true"));
                if dynamic && !collapsed && dynamic_bk.is_none() {
                    dynamic_bk = Some(future_bk);
                }
            }
            (true, b"rc") if section == b"cell" => {
                let num =
                    |k: &[u8]| t.attr(xml, k).and_then(|v| std::str::from_utf8(v).ok()?.trim().parse::<i64>().ok());
                if let (Some(ty), Some(v)) = (num(b"t"), num(b"v")) {
                    cands.push((cell_bk, ty as u32, v));
                }
            }
            (false, b"futureMetadata") | (false, b"cellMetadata") | (false, b"valueMetadata") => section = b"",
            _ => {}
        }
    }
    let Some(ty) = types.iter().position(|n| n == "XLDAPR").map(|i| i as u32 + 1) else { return Ok(None) };
    if let Some(bk) = dynamic_bk {
        found = cands.into_iter().find(|(_, t, v)| *t == ty && *v == bk);
    }
    Ok(found.map(|x| x.0))
}

impl Workbook {
    /// The `cm` index for dynamic-array cells, adding `xl/metadata.xml` if the workbook has no cell
    /// metadata.
    fn dynamic_array_cm(&mut self) -> Result<u32> {
        let wb_part = self.wb_part.clone();
        let rels_path = rels_path_for(&wb_part);
        let rels = self.pkg.read(&rels_path)?;
        let existing = match &rels {
            Some(x) => parse_rels(x)?
                .into_iter()
                .find(|r| !r.external && r.rel_type.ends_with("/sheetMetadata"))
                .map(|r| resolve_target(&wb_part, &r.target)),
            None => None,
        };
        if let Some(part) = existing {
            let x = self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))?;
            return dynamic_cm(&x)?.ok_or_else(|| {
                Error::Refused("the workbook's cell metadata has no dynamic-array entry; not spilling".into())
            });
        }
        let part = "xl/metadata.xml".to_string();
        if self.pkg.read(&part)?.is_some() {
            return Err(Error::Refused("xl/metadata.xml exists but is not linked; not spilling".into()));
        }
        self.pkg.write(&part, METADATA_XML.as_bytes().to_vec());
        let target = crate::sheets::relative_path(&wb_part, &part);
        let (nr, _) = add_relationship(rels, REL_METADATA, &target, false)?;
        self.pkg.write(&rels_path, nr);
        let ct = self.pkg.read("[Content_Types].xml")?.unwrap_or_default();
        if let Some(n) = ensure_content_type(&ct, &part, CT_METADATA)? {
            self.pkg.write("[Content_Types].xml", n);
        }
        Ok(1)
    }

    /// Make the single-cell array formula at `master` a dynamic-array formula whose result spills
    /// over `rows`×`cols` cells, with `values` (row-major, the master's first) as cached results.
    /// Refused, with nothing changed, if any other cell of the area holds a value or formula (Excel
    /// would show `#SPILL!`), or lies in another array formula or a merged range.
    ///
    /// A master that already spills (a dynamic array, `cm` on its cell) is resized: cells of its old
    /// spill may be reused, and those outside the new area are cleared (their style is kept).
    pub fn set_spill(&mut self, sheet: &str, master: &str, rows: u32, cols: u32, values: &[CellValue]) -> Result<()> {
        let at = CellRef::parse(master)?;
        let old = self.array_formulas(sheet)?.into_iter().find(|(m, _)| *m == at).map(|(_, r)| r);
        let old = old.filter(|r| r.first != r.last && self.dynamic_array_masters(sheet).is_ok_and(|v| v.contains(&at)));
        if rows == 0 || cols == 0 || values.len() != (rows * cols) as usize {
            return Err(Error::Refused("spill: values do not match the area".into()));
        }
        let last = CellRef::new(at.row + rows - 1, at.col + cols - 1)
            .map_err(|_| Error::Refused(format!("{master}: the result would spill past the sheet's edge")))?;
        let range = Range { first: at, last };
        let blocked = |what: String| {
            Error::Refused(format!(
                "{master}: the result would spill over {} where {what} (#SPILL! in Excel)",
                range.to_a1()
            ))
        };
        for (_, r) in self.array_formulas(sheet)? {
            if r.first != at
                && !(r.last.row < range.first.row
                    || r.first.row > range.last.row
                    || r.last.col < range.first.col
                    || r.first.col > range.last.col)
            {
                return Err(blocked(format!("the array formula {} is", r.to_a1())));
            }
        }
        for m in crate::layout::merged_ranges(&self.index(sheet)?.xml) {
            if !(m.last.row < range.first.row
                || m.first.row > range.last.row
                || m.last.col < range.first.col
                || m.first.col > range.last.col)
            {
                return Err(blocked(format!("{} is merged", m.to_a1())));
            }
        }
        for (c, cell) in self.cells_in(sheet, range)? {
            let reused = old.is_some_and(|o| o.contains(c));
            if c != at && !reused && (cell.formula.is_some() || cell.value != CellValue::Empty) {
                return Err(blocked(format!("{} is not empty", c.to_a1())));
            }
        }
        let cm = self.dynamic_array_cm()?;
        let idx = self.index(sheet)?;
        idx.make_spill(at, range, cm)?;
        if let Some(o) = old {
            for (c, _) in self.cells_in(sheet, o)? {
                if !range.contains(c) {
                    self.clear(sheet, &c.to_a1())?;
                }
            }
        }
        let idx = self.index(sheet)?;
        for r in 0..rows {
            for c in 0..cols {
                let cell = CellRef { row: at.row + r, col: at.col + c };
                idx.set_cached(cell, values[(r * cols + c) as usize].clone())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_dynamic_entry() {
        assert_eq!(dynamic_cm(METADATA_XML.as_bytes()).unwrap(), Some(1));
        // Excel also writes other metadata types first (rich values): the index follows.
        let x = r#"<metadata xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:xda="http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray"><metadataTypes count="2"><metadataType name="XLRICHVALUE"/><metadataType name="XLDAPR"/></metadataTypes><futureMetadata name="XLRICHVALUE" count="1"><bk/></futureMetadata><futureMetadata name="XLDAPR" count="2"><bk><extLst><ext><xda:dynamicArrayProperties fDynamic="1" fCollapsed="1"/></ext></extLst></bk><bk><extLst><ext><xda:dynamicArrayProperties fDynamic="1" fCollapsed="0"/></ext></extLst></bk></futureMetadata><cellMetadata count="2"><bk><rc t="2" v="0"/></bk><bk><rc t="2" v="1"/></bk></cellMetadata></metadata>"#;
        assert_eq!(dynamic_cm(x.as_bytes()).unwrap(), Some(2));
        assert_eq!(dynamic_cm(b"<metadata><metadataTypes/></metadata>").unwrap(), None);
    }
}
