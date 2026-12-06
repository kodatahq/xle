//! Authoring data validation and conditional formatting. Each change edits
//! only `<dataValidations>` or adds/removes `<conditionalFormatting>`
//! elements (plus a `dxf` record in styles.xml for a highlight's look).

use crate::cellref::{CellRef, Range};
use crate::error::{Error, Result};
use crate::layout::{root_children, set_child};
use crate::structure::splice;
use crate::workbook::Workbook;
use crate::xml::{escape, escape_text, unescape, TokKind, Tokenizer};

/// A space-separated list of ranges (`A1:B2 D4`).
pub fn parse_sqref(s: &str) -> Vec<Range> {
    s.split_whitespace().filter_map(Range::parse).collect()
}

fn sqref_text(rs: &[Range]) -> String {
    rs.iter().map(|r| r.to_a1()).collect::<Vec<_>>().join(" ")
}

fn overlaps(a: &Range, b: &Range) -> bool {
    a.first.row <= b.last.row && b.first.row <= a.last.row && a.first.col <= b.last.col && b.first.col <= a.last.col
}

/// `a` minus `b`, as up to four rectangles.
pub fn subtract(a: &Range, b: &Range) -> Vec<Range> {
    if !overlaps(a, b) {
        return vec![*a];
    }
    let mut out = vec![];
    let r = |r1, c1, r2, c2| Range { first: CellRef { row: r1, col: c1 }, last: CellRef { row: r2, col: c2 } };
    if a.first.row < b.first.row {
        out.push(r(a.first.row, a.first.col, b.first.row - 1, a.last.col));
    }
    if a.last.row > b.last.row {
        out.push(r(b.last.row + 1, a.first.col, a.last.row, a.last.col));
    }
    let (r1, r2) = (a.first.row.max(b.first.row), a.last.row.min(b.last.row));
    if a.first.col < b.first.col {
        out.push(r(r1, a.first.col, r2, b.first.col - 1));
    }
    if a.last.col > b.last.col {
        out.push(r(r1, b.last.col + 1, r2, a.last.col));
    }
    out
}

/// A data validation rule.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Validation {
    /// list, whole, decimal, date, time, textLength, custom
    pub kind: String,
    /// between, notBetween, equal, notEqual, greaterThan, lessThan,
    /// greaterThanOrEqual, lessThanOrEqual (not for list/custom)
    pub operator: Option<String>,
    pub formula1: String,
    pub formula2: Option<String>,
    pub allow_blank: bool,
    pub prompt: Option<(Option<String>, String)>,
    pub error: Option<(Option<String>, String)>,
    /// stop (default), warning, information
    pub error_style: Option<String>,
}

impl Validation {
    fn to_xml(&self, p: &str, sqref: &str) -> String {
        let mut a = format!("<{p}dataValidation type=\"{}\"", escape(&self.kind));
        if let Some(s) = &self.error_style {
            a.push_str(&format!(" errorStyle=\"{}\"", escape(s)));
        }
        if let Some(o) = &self.operator {
            a.push_str(&format!(" operator=\"{}\"", escape(o)));
        }
        if self.allow_blank {
            a.push_str(" allowBlank=\"1\"");
        }
        if self.prompt.is_some() {
            a.push_str(" showInputMessage=\"1\"");
        }
        a.push_str(" showErrorMessage=\"1\"");
        if let Some((t, m)) = &self.error {
            if let Some(t) = t {
                a.push_str(&format!(" errorTitle=\"{}\"", escape(t)));
            }
            a.push_str(&format!(" error=\"{}\"", escape(m)));
        }
        if let Some((t, m)) = &self.prompt {
            if let Some(t) = t {
                a.push_str(&format!(" promptTitle=\"{}\"", escape(t)));
            }
            a.push_str(&format!(" prompt=\"{}\"", escape(m)));
        }
        a.push_str(&format!(" sqref=\"{}\">", escape(sqref)));
        a.push_str(&format!("<{p}formula1>{}</{p}formula1>", escape_text(&self.formula1)));
        if let Some(f2) = &self.formula2 {
            a.push_str(&format!("<{p}formula2>{}</{p}formula2>", escape_text(f2)));
        }
        a.push_str(&format!("</{p}dataValidation>"));
        a
    }
}

/// A conditional formatting rule (`cfRule`), without priority.
#[derive(Debug, Clone, PartialEq)]
pub enum CfRule {
    CellIs {
        operator: String,
        formulas: Vec<String>,
    },
    Expression(String),
    ContainsText(String),
    Duplicates {
        unique: bool,
    },
    Top {
        rank: u32,
        percent: bool,
        bottom: bool,
    },
    Average {
        below: bool,
    },
    /// 2 or 3 colours, low to high.
    ColorScale(Vec<String>),
    DataBar(String),
}

impl CfRule {
    pub fn needs_dxf(&self) -> bool {
        !matches!(self, CfRule::ColorScale(_) | CfRule::DataBar(_))
    }

    fn to_xml(&self, p: &str, dxf: Option<u32>, priority: u32, first: CellRef) -> String {
        let dx = dxf.map(|d| format!(" dxfId=\"{d}\"")).unwrap_or_default();
        let f = |x: &str| format!("<{p}formula>{}</{p}formula>", escape_text(x));
        match self {
            CfRule::CellIs { operator, formulas } => format!(
                "<{p}cfRule type=\"cellIs\"{dx} priority=\"{priority}\" operator=\"{}\">{}</{p}cfRule>",
                escape(operator),
                formulas.iter().map(|x| f(x)).collect::<String>()
            ),
            CfRule::Expression(x) => {
                format!("<{p}cfRule type=\"expression\"{dx} priority=\"{priority}\">{}</{p}cfRule>", f(x))
            }
            CfRule::ContainsText(t) => {
                let q = t.replace('"', "\"\"");
                format!(
                    "<{p}cfRule type=\"containsText\"{dx} priority=\"{priority}\" operator=\"containsText\" text=\"{}\">{}</{p}cfRule>",
                    escape(t),
                    f(&format!("NOT(ISERROR(SEARCH(\"{q}\",{})))", first.to_a1()))
                )
            }
            CfRule::Duplicates { unique } => format!(
                "<{p}cfRule type=\"{}\"{dx} priority=\"{priority}\"/>",
                if *unique { "uniqueValues" } else { "duplicateValues" }
            ),
            CfRule::Top { rank, percent, bottom } => format!(
                "<{p}cfRule type=\"top10\"{dx} priority=\"{priority}\"{}{} rank=\"{rank}\"/>",
                if *percent { " percent=\"1\"" } else { "" },
                if *bottom { " bottom=\"1\"" } else { "" }
            ),
            CfRule::Average { below } => format!(
                "<{p}cfRule type=\"aboveAverage\"{dx} priority=\"{priority}\"{}/>",
                if *below { " aboveAverage=\"0\"" } else { "" }
            ),
            CfRule::ColorScale(cs) => {
                let cfvo = if cs.len() == 3 {
                    format!("<{p}cfvo type=\"min\"/><{p}cfvo type=\"percentile\" val=\"50\"/><{p}cfvo type=\"max\"/>")
                } else {
                    format!("<{p}cfvo type=\"min\"/><{p}cfvo type=\"max\"/>")
                };
                let colors: String = cs.iter().map(|c| format!("<{p}color rgb=\"{}\"/>", escape(c))).collect();
                format!("<{p}cfRule type=\"colorScale\" priority=\"{priority}\"><{p}colorScale>{cfvo}{colors}</{p}colorScale></{p}cfRule>")
            }
            CfRule::DataBar(c) => format!(
                "<{p}cfRule type=\"dataBar\" priority=\"{priority}\"><{p}dataBar><{p}cfvo type=\"min\"/><{p}cfvo type=\"max\"/><{p}color rgb=\"{}\"/></{p}dataBar></{p}cfRule>",
                escape(c)
            ),
        }
    }
}

/// `(sqref, element span)` of each `dataValidation` inside a `<dataValidations>` element.
fn dv_items(x: &[u8]) -> Result<Vec<(Vec<Range>, usize, usize)>> {
    let mut out = vec![];
    let mut tz = Tokenizer::new(x);
    while let Some(t) = tz.next_tok()? {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(x) == b"dataValidation" {
            let end = if t.kind == TokKind::Start {
                tz.skip_to_end()?;
                tz.position()
            } else {
                t.end
            };
            let sq = t.attr(x, b"sqref").map(|v| parse_sqref(&unescape(v))).unwrap_or_default();
            out.push((sq, t.start, end));
        }
    }
    Ok(out)
}

/// Ranges of x14 (extLst) validations or conditional formats: `<xm:sqref>`.
fn ext_sqrefs(xml: &[u8], kind: &[u8]) -> Vec<Range> {
    let mut out = vec![];
    let mut tz = Tokenizer::new(xml);
    let mut inside = 0usize;
    while let Ok(Some(t)) = tz.next_tok() {
        match t.kind {
            TokKind::Start if t.local(xml) == kind => inside += 1,
            TokKind::End if t.local(xml) == kind => inside = inside.saturating_sub(1),
            TokKind::Start if inside > 0 && t.local(xml) == b"sqref" => {
                if let Ok(s) = crate::xml::collect_text(&mut tz, xml, &[]) {
                    out.extend(parse_sqref(&s));
                }
            }
            _ => {}
        }
    }
    out
}

impl Workbook {
    /// Add a validation rule on `ranges`. Cells that already have a rule are
    /// refused unless `replace`, which takes those cells out of the old rules.
    /// Returns the old rules' ranges that were narrowed or removed.
    pub fn add_validation(
        &mut self,
        sheet: &str,
        ranges: &[Range],
        v: &Validation,
        replace: bool,
    ) -> Result<Vec<String>> {
        if v.kind == "list" && v.formula1.starts_with('"') && v.formula1.chars().count() > 257 {
            return Err(Error::Refused(
                "the list is longer than Excel's 255 characters; put the items in cells and use a range".into(),
            ));
        }
        let mut touched = vec![];
        self.edit_sheet_part(sheet, |xml| {
            let ext = ext_sqrefs(xml, b"dataValidation");
            if let Some(r) = ext.iter().find(|e| ranges.iter().any(|r| overlaps(e, r))) {
                return Err(Error::Refused(format!(
                    "{} has a validation rule stored in an Excel 2010 extension; change it in Excel",
                    r.to_a1()
                )));
            }
            let (p, kids, _) = root_children(xml)?;
            let cur = kids.iter().find(|k| k.local == b"dataValidations").map(|k| xml[k.start..k.end].to_vec());
            let mut items: Vec<String> = vec![];
            if let Some(c) = &cur {
                for (sq, s0, e0) in dv_items(c)? {
                    let el = String::from_utf8_lossy(&c[s0..e0]).into_owned();
                    let hit = sq.iter().any(|a| ranges.iter().any(|b| overlaps(a, b)));
                    if !hit {
                        items.push(el);
                        continue;
                    }
                    if !replace {
                        return Err(Error::Refused(format!(
                            "{} already has a validation rule; pass replace to take those cells out of it",
                            sqref_text(&sq)
                        )));
                    }
                    let mut rest = sq.clone();
                    for b in ranges {
                        rest = rest.iter().flat_map(|a| subtract(a, b)).collect();
                    }
                    touched.push(sqref_text(&sq));
                    if !rest.is_empty() {
                        let old = format!("sqref=\"{}\"", escape(&sqref_text(&sq)));
                        let q = el.find("sqref=\"").map(|i| {
                            let j = el[i + 7..].find('"').map(|j| i + 8 + j).unwrap_or(el.len());
                            el[i..j].to_string()
                        });
                        let new_el = match q {
                            Some(q) => el.replacen(&q, &format!("sqref=\"{}\"", escape(&sqref_text(&rest))), 1),
                            None => el.replace(&old, ""),
                        };
                        items.push(new_el);
                    }
                }
            }
            items.push(v.to_xml(&p, &sqref_text(ranges)));
            let open = format!("<{p}dataValidations count=\"{}\">", items.len());
            let new = format!("{open}{}</{p}dataValidations>", items.concat());
            set_child(xml, b"dataValidations", Some(new.as_bytes()))
        })?;
        Ok(touched)
    }

    /// Remove validation from `ranges` (rules shrink or go). Returns the rules changed.
    pub fn remove_validation(&mut self, sheet: &str, ranges: &[Range]) -> Result<Vec<String>> {
        let mut touched = vec![];
        self.edit_sheet_part(sheet, |xml| {
            let (p, kids, _) = root_children(xml)?;
            let Some(k) = kids.iter().find(|k| k.local == b"dataValidations") else { return Ok(None) };
            let c = xml[k.start..k.end].to_vec();
            let mut items = vec![];
            for (sq, s0, e0) in dv_items(&c)? {
                let el = String::from_utf8_lossy(&c[s0..e0]).into_owned();
                if !sq.iter().any(|a| ranges.iter().any(|b| overlaps(a, b))) {
                    items.push(el);
                    continue;
                }
                touched.push(sqref_text(&sq));
                let mut rest = sq.clone();
                for b in ranges {
                    rest = rest.iter().flat_map(|a| subtract(a, b)).collect();
                }
                if !rest.is_empty() {
                    let i = el.find("sqref=\"").unwrap_or(0);
                    let j = el[i + 7..].find('"').map(|j| i + 8 + j).unwrap_or(el.len());
                    items.push(el.replacen(&el[i..j], &format!("sqref=\"{}\"", escape(&sqref_text(&rest))), 1));
                }
            }
            if touched.is_empty() {
                return Ok(None);
            }
            let new = if items.is_empty() {
                None
            } else {
                Some(format!("<{p}dataValidations count=\"{}\">{}</{p}dataValidations>", items.len(), items.concat()))
            };
            set_child(xml, b"dataValidations", new.as_deref().map(str::as_bytes))
        })?;
        Ok(touched)
    }

    /// Add a conditional format on `ranges`, after the sheet's existing ones
    /// (lowest precedence). `dxf` is the highlight's look (see `add_dxf`).
    pub fn add_cond_format(&mut self, sheet: &str, ranges: &[Range], rule: &CfRule, dxf: Option<u32>) -> Result<u32> {
        let first = ranges.first().map(|r| r.first).ok_or_else(|| Error::InvalidRef("no range".into()))?;
        let mut prio = 0;
        self.edit_sheet_part(sheet, |xml| {
            // Next priority after every rule on the sheet, x14 ones included.
            let mut max = 0u32;
            let mut tz = Tokenizer::new(xml);
            while let Some(t) = tz.next_tok()? {
                if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(xml) == b"cfRule" {
                    if let Some(v) =
                        t.attr(xml, b"priority").and_then(|v| std::str::from_utf8(v).ok()?.parse::<u32>().ok())
                    {
                        max = max.max(v);
                    }
                }
            }
            prio = max + 1;
            let (p, kids, close) = root_children(xml)?;
            let el = format!(
                "<{p}conditionalFormatting sqref=\"{}\">{}</{p}conditionalFormatting>",
                escape(&sqref_text(ranges)),
                rule.to_xml(&p, dxf, prio, first)
            );
            // After the last existing <conditionalFormatting>, else at its schema position.
            let at = match kids.iter().rev().find(|k| k.local == b"conditionalFormatting") {
                Some(k) => k.end,
                None => crate::layout::insert_pos(&kids, close, b"conditionalFormatting"),
            };
            Ok(Some(splice(xml, at, at, el.as_bytes())))
        })?;
        Ok(prio)
    }

    /// Remove conditional formats whose ranges lie entirely inside `ranges`.
    /// Formats that only partly overlap are refused (they would change shape).
    pub fn remove_cond_formats(&mut self, sheet: &str, ranges: &[Range]) -> Result<Vec<String>> {
        let mut removed = vec![];
        self.edit_sheet_part(sheet, |xml| {
            let (_, kids, _) = root_children(xml)?;
            let inside = |r: &Range| ranges.iter().any(|b| subtract(r, b).is_empty());
            let mut spans = vec![];
            for k in kids.iter().filter(|k| k.local == b"conditionalFormatting") {
                let el = &xml[k.start..k.end];
                let mut tz = Tokenizer::new(el);
                let sq = match tz.next_tok()? {
                    Some(t) => t.attr(el, b"sqref").map(|v| parse_sqref(&unescape(v))).unwrap_or_default(),
                    None => vec![],
                };
                if !sq.iter().any(|a| ranges.iter().any(|b| overlaps(a, b))) {
                    continue;
                }
                if !sq.iter().all(inside) {
                    return Err(Error::Refused(format!(
                        "the conditional format on {} reaches outside the range; remove it on its whole range or change it in Excel",
                        sqref_text(&sq)
                    )));
                }
                removed.push(sqref_text(&sq));
                spans.push((k.start, k.end));
            }
            if spans.is_empty() {
                return Ok(None);
            }
            Ok(Some(crate::rels::remove_spans(xml, &spans)))
        })?;
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtract_rects() {
        let a = Range::parse("A1:C3").unwrap();
        assert_eq!(subtract(&a, &Range::parse("B2").unwrap()).len(), 4);
        assert_eq!(subtract(&a, &Range::parse("A1:C3").unwrap()), vec![]);
        let r: Vec<String> = subtract(&a, &Range::parse("A1:C1").unwrap()).iter().map(|r| r.to_a1()).collect();
        assert_eq!(r, vec!["A2:C3"]);
    }

    #[test]
    fn validation_add_replace_remove() {
        let mut wb = Workbook::new(&["S"]).unwrap();
        let v =
            Validation { kind: "list".into(), formula1: "\"Yes,No\"".into(), allow_blank: true, ..Default::default() };
        wb.add_validation("S", &[Range::parse("B2:B9").unwrap()], &v, false).unwrap();
        let w = Validation {
            kind: "whole".into(),
            operator: Some("between".into()),
            formula1: "1".into(),
            formula2: Some("10".into()),
            ..Default::default()
        };
        assert!(wb.add_validation("S", &[Range::parse("B5").unwrap()], &w, false).is_err());
        wb.add_validation("S", &[Range::parse("B5").unwrap()], &w, true).unwrap();
        let x = String::from_utf8(wb.sheet_xml("S").unwrap()).unwrap();
        assert!(x.contains(r#"<dataValidations count="2"><dataValidation type="list" allowBlank="1" showErrorMessage="1" sqref="B2:B4 B6:B9"><formula1>"Yes,No"</formula1></dataValidation><dataValidation type="whole" operator="between" showErrorMessage="1" sqref="B5"><formula1>1</formula1><formula2>10</formula2></dataValidation></dataValidations><pageMargins"#), "{x}");
        wb.remove_validation("S", &[Range::parse("B1:B9").unwrap()]).unwrap();
        assert!(!String::from_utf8(wb.sheet_xml("S").unwrap()).unwrap().contains("dataValidation"));
    }

    #[test]
    fn cond_formats_in_order_with_priorities() {
        let mut wb = Workbook::new(&["S"]).unwrap();
        let d = wb.add_dxf(Some("FF9C0006"), false, false, Some("FFFFC7CE")).unwrap();
        assert_eq!(d, 0);
        let r = [Range::parse("C2:C9").unwrap()];
        let p1 = wb
            .add_cond_format(
                "S",
                &r,
                &CfRule::CellIs { operator: "greaterThan".into(), formulas: vec!["100".into()] },
                Some(d),
            )
            .unwrap();
        let p2 =
            wb.add_cond_format("S", &r, &CfRule::ColorScale(vec!["FFF8696B".into(), "FF63BE7B".into()]), None).unwrap();
        assert_eq!((p1, p2), (1, 2));
        let x = String::from_utf8(wb.sheet_xml("S").unwrap()).unwrap();
        assert!(x.contains(r#"<sheetData/><conditionalFormatting sqref="C2:C9"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>100</formula></cfRule></conditionalFormatting><conditionalFormatting sqref="C2:C9"><cfRule type="colorScale" priority="2">"#), "{x}");
        assert!(wb.remove_cond_formats("S", &[Range::parse("C2:C5").unwrap()]).is_err());
        assert_eq!(
            wb.remove_cond_formats("S", &[Range::parse("C:C").unwrap_or(Range::parse("C1:C100").unwrap())])
                .unwrap()
                .len(),
            2
        );
        let st = String::from_utf8(wb.read_part("xl/styles.xml").unwrap().unwrap()).unwrap();
        assert!(st.contains(r#"<dxfs count="1"><dxf><font><color rgb="FF9C0006"/></font><fill>"#), "{st}");
    }
}
