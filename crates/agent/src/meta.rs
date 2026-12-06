//! Workbook metadata an agent needs to orient itself: number formats (for
//! date detection), defined names, Excel tables, and what hangs off each
//! sheet (charts, pivots, comments…). Everything is read from the package
//! without modifying it.

use crate::util::{count_tag, E};
use std::collections::HashMap;
use xle_core::rels::{parse_rels, rels_path_for, resolve_target};
use xle_core::xml::{unescape, TokKind, Tokenizer};
use xle_core::{Range, SheetKind, Workbook};

#[derive(Debug, Clone)]
pub struct DefinedName {
    pub name: String,
    /// Sheet name for sheet-scoped names.
    pub scope: Option<String>,
    pub refers_to: String,
    pub hidden: bool,
}

impl DefinedName {
    /// Built-in names like `_xlnm.Print_Area` and hidden names are noise for agents.
    pub fn is_user_facing(&self) -> bool {
        !self.hidden && !self.name.starts_with("_xlnm.") && !self.name.starts_with("_xl")
    }
}

#[derive(Debug, Clone)]
pub struct TableInfo {
    pub name: String,
    pub sheet: String,
    pub range: Range,
    pub columns: Vec<String>,
    pub header_rows: u32,
    pub totals_rows: u32,
}

impl TableInfo {
    /// Data body (without header and totals rows).
    pub fn data_range(&self) -> Option<Range> {
        let mut r = self.range;
        r.first.row += self.header_rows;
        r.last.row = r.last.row.saturating_sub(self.totals_rows);
        (r.first.row <= r.last.row).then_some(r)
    }
}

#[derive(Debug, Clone, Default)]
pub struct SheetExtras {
    pub charts: usize,
    pub images: usize,
    pub pivots: usize,
    pub comments: usize,
    pub tables: Vec<usize>,
}

pub struct Meta {
    pub date1904: bool,
    /// cellXfs index -> numFmtId
    pub xf_numfmt: Vec<u32>,
    pub custom_fmts: HashMap<u32, String>,
    pub names: Vec<DefinedName>,
    pub tables: Vec<TableInfo>,
    /// Same order as `Workbook::sheets()`.
    pub extras: Vec<SheetExtras>,
    pub parts: Vec<String>,
}

fn rels_of(wb: &mut Workbook, part: &str) -> Vec<xle_core::rels::Relationship> {
    match wb.read_part(&rels_path_for(part)) {
        Ok(Some(x)) => parse_rels(&x).unwrap_or_default(),
        _ => vec![],
    }
}

impl Meta {
    pub fn load(wb: &mut Workbook) -> Result<Meta, E> {
        let wb_part = wb.workbook_part().to_string();
        let wb_xml = wb.read_part(&wb_part)?.unwrap_or_default();
        let sheet_names = wb.sheet_names();
        let mut m = Meta {
            date1904: false,
            xf_numfmt: vec![],
            custom_fmts: HashMap::new(),
            names: vec![],
            tables: vec![],
            extras: vec![SheetExtras::default(); sheet_names.len()],
            parts: wb.part_names(),
        };

        // workbook.xml: date system and defined names.
        let mut tz = Tokenizer::new(&wb_xml);
        while let Some(t) = tz.next_tok()? {
            if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
                continue;
            }
            match t.local(&wb_xml) {
                b"workbookPr" => {
                    m.date1904 = matches!(t.attr(&wb_xml, b"date1904"), Some(b"1") | Some(b"true"));
                }
                b"definedName" if t.kind == TokKind::Start => {
                    let name = t.attr(&wb_xml, b"name").map(|v| unescape(v).into_owned()).unwrap_or_default();
                    let scope = t
                        .attr(&wb_xml, b"localSheetId")
                        .and_then(|v| std::str::from_utf8(v).ok()?.parse::<usize>().ok())
                        .and_then(|i| sheet_names.get(i).cloned());
                    let hidden = matches!(t.attr(&wb_xml, b"hidden"), Some(b"1") | Some(b"true"));
                    let refers_to = xle_core::xml::collect_text(&mut tz, &wb_xml, &[])?;
                    m.names.push(DefinedName { name, scope, refers_to, hidden });
                }
                _ => {}
            }
        }

        // styles.xml: cellXfs -> numFmtId, custom number formats.
        let wb_rels = rels_of(wb, &wb_part);
        if let Some(r) = wb_rels.iter().find(|r| r.rel_type.ends_with("/styles") && !r.external) {
            let p = resolve_target(&wb_part, &r.target);
            if let Some(x) = wb.read_part(&p)? {
                let mut tz = Tokenizer::new(&x);
                let mut in_cell_xfs = false;
                while let Some(t) = tz.next_tok()? {
                    match t.kind {
                        TokKind::Start | TokKind::Empty => match t.local(&x) {
                            b"numFmt" => {
                                let id =
                                    t.attr(&x, b"numFmtId").and_then(|v| std::str::from_utf8(v).ok()?.parse().ok());
                                let code = t.attr(&x, b"formatCode").map(|v| unescape(v).into_owned());
                                if let (Some(id), Some(code)) = (id, code) {
                                    m.custom_fmts.insert(id, code);
                                }
                            }
                            b"cellXfs" => in_cell_xfs = t.kind == TokKind::Start,
                            b"xf" if in_cell_xfs => {
                                let id = t
                                    .attr(&x, b"numFmtId")
                                    .and_then(|v| std::str::from_utf8(v).ok()?.parse().ok())
                                    .unwrap_or(0);
                                m.xf_numfmt.push(id);
                                if t.kind == TokKind::Start {
                                    tz.skip_to_end()?;
                                }
                            }
                            _ => {}
                        },
                        TokKind::End if t.local(&x) == b"cellXfs" => in_cell_xfs = false,
                        _ => {}
                    }
                }
            }
        }

        // Per-sheet relationships: tables, drawings (charts, images), pivots, comments.
        let sheets: Vec<_> = wb.sheets().to_vec();
        for (i, s) in sheets.iter().enumerate() {
            let Some(part) = s.part.clone() else { continue };
            for r in rels_of(wb, &part) {
                if r.external {
                    continue;
                }
                let target = resolve_target(&part, &r.target);
                let ty = r.rel_type.as_str();
                if ty.ends_with("/table") {
                    if let Some(x) = wb.read_part(&target)? {
                        if let Some(t) = parse_table(&x, &s.name) {
                            m.extras[i].tables.push(m.tables.len());
                            m.tables.push(t);
                        }
                    }
                } else if ty.ends_with("/pivotTable") {
                    m.extras[i].pivots += 1;
                } else if ty.ends_with("/comments") {
                    if let Some(x) = wb.read_part(&target)? {
                        m.extras[i].comments += count_tag(&x, b"comment");
                    }
                } else if ty.ends_with("/drawing") {
                    for dr in rels_of(wb, &target) {
                        if dr.rel_type.ends_with("/chart") {
                            m.extras[i].charts += 1;
                        } else if dr.rel_type.ends_with("/image") {
                            m.extras[i].images += 1;
                        }
                    }
                }
            }
            if s.kind == SheetKind::Chartsheet && m.extras[i].charts == 0 {
                m.extras[i].charts = 1;
            }
        }
        Ok(m)
    }

    pub fn numfmt_code(&self, style: Option<u32>) -> Option<String> {
        let id = *self.xf_numfmt.get(style? as usize)?;
        if id == 0 {
            return None;
        }
        self.custom_fmts.get(&id).cloned().or_else(|| builtin_format(id).map(str::to_string))
    }

    pub fn is_date_style(&self, style: Option<u32>) -> bool {
        let Some(id) = style.and_then(|s| self.xf_numfmt.get(s as usize).copied()) else { return false };
        match id {
            14..=22 | 45..=47 | 27..=36 | 50..=58 => true,
            _ => self.custom_fmts.get(&id).is_some_and(|c| is_date_format(c)),
        }
    }

    pub fn find_table(&self, name: &str) -> Option<&TableInfo> {
        self.tables.iter().find(|t| t.name.eq_ignore_ascii_case(name))
    }

    /// Resolve a defined name, preferring a sheet-scoped one for `sheet_hint`.
    pub fn find_name(&self, name: &str, sheet_hint: Option<&str>) -> Option<&DefinedName> {
        let matches = || self.names.iter().filter(|n| n.name.eq_ignore_ascii_case(name));
        if let Some(h) = sheet_hint {
            if let Some(n) = matches().find(|n| n.scope.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(h))) {
                return Some(n);
            }
        }
        matches().find(|n| n.scope.is_none()).or_else(|| matches().next())
    }

    pub fn count_parts(&self, pred: impl Fn(&str) -> bool) -> usize {
        self.parts.iter().filter(|p| pred(&p.to_ascii_lowercase())).count()
    }
}

fn parse_table(x: &[u8], sheet: &str) -> Option<TableInfo> {
    let mut tz = Tokenizer::new(x);
    let mut t_info: Option<TableInfo> = None;
    while let Ok(Some(t)) = tz.next_tok() {
        if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
            continue;
        }
        match t.local(x) {
            b"table" if t_info.is_none() => {
                let get = |k: &[u8]| t.attr(x, k).map(|v| unescape(v).into_owned());
                let name = get(b"displayName").or_else(|| get(b"name"))?;
                let range = Range::parse(&get(b"ref")?)?;
                let header_rows = get(b"headerRowCount").and_then(|v| v.parse().ok()).unwrap_or(1);
                let totals_rows = get(b"totalsRowCount").and_then(|v| v.parse().ok()).unwrap_or(0);
                t_info = Some(TableInfo {
                    name,
                    sheet: sheet.to_string(),
                    range,
                    columns: vec![],
                    header_rows,
                    totals_rows,
                });
            }
            b"tableColumn" => {
                if let (Some(ti), Some(n)) = (t_info.as_mut(), t.attr(x, b"name")) {
                    ti.columns.push(xle_core::xml::decode_xstring(&unescape(n)).into_owned());
                }
                if t.kind == TokKind::Start {
                    let _ = tz.skip_to_end();
                }
            }
            _ => {}
        }
    }
    t_info
}

/// Built-in number formats (ECMA-376 §18.8.30) that are not "General".
fn builtin_format(id: u32) -> Option<&'static str> {
    Some(match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => "mm-dd-yy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yy h:mm",
        37 => "#,##0 ;(#,##0)",
        38 => "#,##0 ;[Red](#,##0)",
        39 => "#,##0.00;(#,##0.00)",
        40 => "#,##0.00;[Red](#,##0.00)",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mmss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => return None,
    })
}

/// A custom format is a date/time format if, once quoted text, escapes and
/// bracketed sections (colors, locales, conditions) are removed, it still
/// contains date/time tokens.
pub fn is_date_format(code: &str) -> bool {
    let first = code.split(';').next().unwrap_or("");
    let mut out = String::new();
    let mut chars = first.chars().peekable();
    let mut elapsed = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                for d in chars.by_ref() {
                    if d == '"' {
                        break;
                    }
                }
            }
            '\\' | '_' | '*' => {
                chars.next();
            }
            '[' => {
                let mut inner = String::new();
                for d in chars.by_ref() {
                    if d == ']' {
                        break;
                    }
                    inner.push(d);
                }
                let l = inner.to_ascii_lowercase();
                if !l.is_empty() && l.chars().all(|c| matches!(c, 'h' | 'm' | 's')) {
                    elapsed = true;
                }
            }
            _ => out.push(c.to_ascii_lowercase()),
        }
    }
    let out = out.replace("general", "");
    elapsed || out.chars().any(|c| matches!(c, 'y' | 'd' | 'h' | 's')) || (out.contains('m') && !out.contains('0'))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn date_formats() {
        assert!(is_date_format("yyyy-mm-dd"));
        assert!(is_date_format("[$-409]mmmm d, yyyy;@"));
        assert!(is_date_format("[h]:mm"));
        assert!(!is_date_format("0.00%"));
        assert!(!is_date_format("[Red]#,##0.00"));
        assert!(!is_date_format("\"days\" 0"));
        assert!(!is_date_format("General"));
        assert!(!is_date_format("#,##0_);(#,##0)"));
    }
}
