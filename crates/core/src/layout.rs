//! Sheet layout edits: column widths and visibility, frozen panes, merged
//! cells. Each edit rewrites one child element of `<worksheet>` (`<cols>`,
//! `<sheetViews>`, `<mergeCells>`), placed where the schema requires it; cell
//! data and every other element stay byte-identical.

use crate::cellref::{CellRef, Range};
use crate::error::{Error, Result};
use crate::structure::splice;
use crate::workbook::{SheetKind, Workbook};
use crate::xml::{escape, prefix_of, unescape, TokKind, Tokenizer};

/// Children of `<worksheet>` in schema order (ECMA-376 CT_Worksheet).
pub const WORKSHEET_ORDER: &[&[u8]] = &[
    b"sheetPr",
    b"dimension",
    b"sheetViews",
    b"sheetFormatPr",
    b"cols",
    b"sheetData",
    b"sheetCalcPr",
    b"sheetProtection",
    b"protectedRanges",
    b"scenarios",
    b"autoFilter",
    b"sortState",
    b"dataConsolidate",
    b"customSheetViews",
    b"mergeCells",
    b"phoneticPr",
    b"conditionalFormatting",
    b"dataValidations",
    b"hyperlinks",
    b"printOptions",
    b"pageMargins",
    b"pageSetup",
    b"headerFooter",
    b"rowBreaks",
    b"colBreaks",
    b"customProperties",
    b"cellWatches",
    b"ignoredErrors",
    b"smartTags",
    b"drawing",
    b"legacyDrawing",
    b"legacyDrawingHF",
    b"drawingHF",
    b"picture",
    b"oleObjects",
    b"controls",
    b"webPublishItems",
    b"tableParts",
    b"extLst",
];

/// A direct child of the root element.
#[derive(Debug, Clone)]
pub struct Child {
    pub local: Vec<u8>,
    pub start: usize,
    pub end: usize,
}

/// Root element prefix (e.g. `x:` or empty), children, and the offset of the root's close tag.
pub fn root_children(xml: &[u8]) -> Result<(String, Vec<Child>, usize)> {
    let mut tz = Tokenizer::new(xml);
    let mut prefix = None;
    let mut kids = vec![];
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start if prefix.is_none() => {
                prefix = Some(String::from_utf8_lossy(prefix_of(t.qname(xml))).into_owned());
            }
            TokKind::Start => {
                tz.skip_to_end()?;
                kids.push(Child { local: t.local(xml).to_vec(), start: t.start, end: tz.position() });
            }
            TokKind::Empty if prefix.is_some() => {
                kids.push(Child { local: t.local(xml).to_vec(), start: t.start, end: t.end })
            }
            TokKind::End => return Ok((prefix.unwrap_or_default(), kids, t.start)),
            _ => {}
        }
    }
    Err(Error::Xml("worksheet root element is not closed".into()))
}

fn order_of(local: &[u8]) -> usize {
    WORKSHEET_ORDER.iter().position(|x| *x == local).unwrap_or(WORKSHEET_ORDER.len())
}

/// Where a new `local` child goes: after the last child that comes before it in schema order.
pub fn insert_pos(kids: &[Child], close: usize, local: &[u8]) -> usize {
    let o = order_of(local);
    kids.iter().find(|k| order_of(&k.local) > o).map(|k| k.start).unwrap_or(close)
}

/// Replace the first `local` child with `new` (remove it when `new` is None),
/// or insert `new` at its schema position. Returns None if nothing changed.
pub fn set_child(xml: &[u8], local: &[u8], new: Option<&[u8]>) -> Result<Option<Vec<u8>>> {
    let (_, kids, close) = root_children(xml)?;
    match (kids.iter().find(|k| k.local == local), new) {
        (Some(k), Some(n)) if &xml[k.start..k.end] == n => Ok(None),
        (Some(k), n) => Ok(Some(splice(xml, k.start, k.end, n.unwrap_or_default()))),
        (None, None) => Ok(None),
        (None, Some(n)) => {
            let at = insert_pos(&kids, close, local);
            Ok(Some(splice(xml, at, at, n)))
        }
    }
}

/// Attributes of an element's open tag, in order, with raw (escaped) values.
fn attrs_of(el: &[u8]) -> Vec<(String, String)> {
    let mut tz = Tokenizer::new(el);
    match tz.next_tok() {
        Ok(Some(t)) => t
            .attrs(el)
            .map(|(k, v)| (String::from_utf8_lossy(k).into_owned(), String::from_utf8_lossy(v).into_owned()))
            .collect(),
        _ => vec![],
    }
}

fn fmt_width(w: f64) -> String {
    let s = format!("{:.6}", (w * 1e6).round() / 1e6);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Width and visibility to apply to a span of columns.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ColChange {
    /// `Some(Some(w))` set the width (in characters), `Some(None)` back to the default width.
    pub width: Option<Option<f64>>,
    pub hidden: Option<bool>,
}

/// New `<cols>` element for `cols` (the existing element, if any) with `ch`
/// applied to columns `c1..=c2`. Untouched `<col>` records keep their bytes.
/// Returns None when no `<col>` record is left.
pub fn edit_cols(cols: Option<&[u8]>, prefix: &str, c1: u32, c2: u32, ch: &ColChange) -> Result<Option<Vec<u8>>> {
    // (min, max, Some(raw bytes) for untouched records | attrs for rebuilt ones)
    enum Rec {
        Raw(Vec<u8>),
        Attrs(Vec<(String, String)>),
    }
    let mut recs: Vec<(u32, u32, Rec)> = vec![];
    let mut open_tag = format!("<{prefix}cols>").into_bytes();
    let mut close_tag = format!("</{prefix}cols>").into_bytes();
    if let Some(x) = cols {
        let mut tz = Tokenizer::new(x);
        while let Some(t) = tz.next_tok()? {
            match t.kind {
                TokKind::Start if t.local(x) == b"cols" => {
                    open_tag = x[t.start..t.end].to_vec();
                }
                TokKind::End if t.local(x) == b"cols" => close_tag = x[t.start..t.end].to_vec(),
                TokKind::Start | TokKind::Empty if t.local(x) == b"col" => {
                    let end = if t.kind == TokKind::Start {
                        tz.skip_to_end()?;
                        tz.position()
                    } else {
                        t.end
                    };
                    let el = &x[t.start..end];
                    let num =
                        |k: &[u8]| t.attr(x, k).and_then(|v| std::str::from_utf8(v).ok()?.trim().parse::<u32>().ok());
                    let (Some(a), Some(b)) = (num(b"min"), num(b"max")) else { continue };
                    recs.push((a, b, Rec::Raw(el.to_vec())));
                }
                _ => {}
            }
        }
    }
    let apply = |mut attrs: Vec<(String, String)>, a: u32, b: u32| -> Option<Vec<(String, String)>> {
        let set = |attrs: &mut Vec<(String, String)>, k: &str, v: Option<String>| match (
            attrs.iter().position(|(x, _)| x == k),
            v,
        ) {
            (Some(i), Some(v)) => attrs[i].1 = v,
            (Some(i), None) => {
                attrs.remove(i);
            }
            (None, Some(v)) => attrs.push((k.to_string(), v)),
            (None, None) => {}
        };
        set(&mut attrs, "min", Some(a.to_string()));
        set(&mut attrs, "max", Some(b.to_string()));
        if let Some(w) = ch.width {
            set(&mut attrs, "width", w.map(fmt_width));
            set(&mut attrs, "customWidth", w.map(|_| "1".to_string()));
            set(&mut attrs, "bestFit", None);
        }
        if let Some(h) = ch.hidden {
            set(&mut attrs, "hidden", h.then(|| "1".to_string()));
        }
        // A record needs a width; one that only names columns is dropped.
        if !attrs.iter().any(|(k, _)| !matches!(k.as_str(), "min" | "max" | "width" | "customWidth"))
            && !attrs.iter().any(|(k, _)| k == "width")
        {
            return None;
        }
        if !attrs.iter().any(|(k, _)| k == "width") {
            attrs.push(("width".into(), "8.7109375".into()));
        }
        Some(attrs)
    };
    let mut out: Vec<(u32, u32, Rec)> = vec![];
    let mut covered: Vec<(u32, u32)> = vec![];
    for (a, b, r) in recs {
        if b < c1 || a > c2 {
            out.push((a, b, r));
            continue;
        }
        let attrs = match &r {
            Rec::Raw(el) => attrs_of(el),
            Rec::Attrs(x) => x.clone(),
        };
        if a < c1 {
            out.push((a, c1 - 1, Rec::Attrs(apply_keep(&attrs, a, c1 - 1))));
        }
        let (m1, m2) = (a.max(c1), b.min(c2));
        covered.push((m1, m2));
        if let Some(x) = apply(attrs.clone(), m1, m2) {
            out.push((m1, m2, Rec::Attrs(x)));
        }
        if b > c2 {
            out.push((c2 + 1, b, Rec::Attrs(apply_keep(&attrs, c2 + 1, b))));
        }
    }
    // Columns with no record yet.
    covered.sort();
    let mut next = c1;
    let mut gaps = vec![];
    for (a, b) in &covered {
        if *a > next {
            gaps.push((next, a - 1));
        }
        next = next.max(b + 1);
    }
    if next <= c2 {
        gaps.push((next, c2));
    }
    for (a, b) in gaps {
        if let Some(x) = apply(vec![], a, b) {
            out.push((a, b, Rec::Attrs(x)));
        }
    }
    out.sort_by_key(|(a, _, _)| *a);
    if out.is_empty() {
        return Ok(None);
    }
    let mut x = open_tag;
    for (_, _, r) in out {
        match r {
            Rec::Raw(b) => x.extend(b),
            Rec::Attrs(attrs) => {
                x.extend(format!("<{prefix}col").into_bytes());
                for (k, v) in attrs {
                    x.extend(format!(" {k}=\"{v}\"").into_bytes());
                }
                x.extend(b"/>");
            }
        }
    }
    x.extend(close_tag);
    Ok(Some(x))
}

fn apply_keep(attrs: &[(String, String)], a: u32, b: u32) -> Vec<(String, String)> {
    attrs
        .iter()
        .map(|(k, v)| match k.as_str() {
            "min" => (k.clone(), a.to_string()),
            "max" => (k.clone(), b.to_string()),
            _ => (k.clone(), v.clone()),
        })
        .collect()
}

/// Width of each column in `c1..=c2` as stored (`None`: default width).
pub fn col_widths(xml: &[u8]) -> Vec<(u32, u32, Option<f64>, bool)> {
    let mut out = vec![];
    let mut tz = Tokenizer::new(xml);
    while let Ok(Some(t)) = tz.next_tok() {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) {
            match t.local(xml) {
                b"col" => {
                    let num =
                        |k: &[u8]| t.attr(xml, k).and_then(|v| std::str::from_utf8(v).ok()?.trim().parse::<f64>().ok());
                    if let (Some(a), Some(b)) = (num(b"min"), num(b"max")) {
                        let hidden = matches!(t.attr(xml, b"hidden"), Some(b"1") | Some(b"true"));
                        out.push((a as u32, b as u32, num(b"width"), hidden));
                    }
                }
                b"sheetData" => break,
                _ => {}
            }
        }
    }
    out
}

/// The `<sheetViews>` element with the first `<sheetView>`'s panes frozen at
/// `top_left` (None: no frozen panes).
fn freeze_views(views: Option<&[u8]>, prefix: &str, top_left: Option<CellRef>) -> Result<Vec<u8>> {
    let p = prefix;
    let pane = top_left.filter(|c| c.row > 1 || c.col > 1).map(|c| {
        let (x, y) = (c.col - 1, c.row - 1);
        let active = match (x > 0, y > 0) {
            (true, true) => "bottomRight",
            (true, false) => "topRight",
            _ => "bottomLeft",
        };
        let mut s = format!("<{p}pane");
        if x > 0 {
            s.push_str(&format!(" xSplit=\"{x}\""));
        }
        if y > 0 {
            s.push_str(&format!(" ySplit=\"{y}\""));
        }
        let a1 = c.to_a1();
        s.push_str(&format!(
            " topLeftCell=\"{a1}\" activePane=\"{active}\" state=\"frozen\"/><{p}selection pane=\"{active}\" activeCell=\"{a1}\" sqref=\"{a1}\"/>"
        ));
        s.into_bytes()
    });
    let Some(v) = views else {
        let mut s = format!("<{p}sheetViews><{p}sheetView workbookViewId=\"0\"").into_bytes();
        match pane {
            Some(pn) => {
                s.push(b'>');
                s.extend(pn);
                s.extend(format!("</{p}sheetView></{p}sheetViews>").into_bytes());
            }
            None => s.extend(format!("/></{p}sheetViews>").into_bytes()),
        }
        return Ok(s);
    };
    let mut tz = Tokenizer::new(v);
    while let Some(t) = tz.next_tok()? {
        if !matches!(t.kind, TokKind::Start | TokKind::Empty) || t.local(v) != b"sheetView" {
            continue;
        }
        let q = String::from_utf8_lossy(t.qname(v)).into_owned();
        // Children of this sheetView, minus panes and selections.
        let mut kept: Vec<u8> = vec![];
        let end;
        if t.kind == TokKind::Start {
            loop {
                let Some(u) = tz.next_tok()? else { return Err(Error::Xml("unclosed sheetView".into())) };
                match u.kind {
                    TokKind::Start => {
                        tz.skip_to_end()?;
                        if !matches!(u.local(v), b"pane" | b"selection") {
                            kept.extend_from_slice(&v[u.start..tz.position()]);
                        }
                    }
                    TokKind::Empty => {
                        if !matches!(u.local(v), b"pane" | b"selection") {
                            kept.extend_from_slice(&v[u.start..u.end]);
                        }
                    }
                    TokKind::End => {
                        end = u.end;
                        break;
                    }
                    _ => kept.extend_from_slice(&v[u.start..u.end]),
                }
            }
        } else {
            end = t.end;
        }
        let open_end = if t.kind == TokKind::Empty { t.end - 2 } else { t.end - 1 };
        let mut el = v[t.start..open_end].to_vec();
        let kids: Vec<u8> = pane.clone().unwrap_or_default().into_iter().chain(kept).collect();
        if kids.is_empty() {
            el.extend(b"/>");
        } else {
            el.push(b'>');
            el.extend(kids);
            el.extend(format!("</{q}>").into_bytes());
        }
        return Ok(splice(v, t.start, end, &el));
    }
    Err(Error::Refused("sheetViews has no sheetView".into()))
}

/// Merged ranges of a worksheet part.
pub fn merged_ranges(xml: &[u8]) -> Vec<Range> {
    let mut out = vec![];
    let mut tz = Tokenizer::new(xml);
    let mut in_merge = false;
    while let Ok(Some(t)) = tz.next_tok() {
        match t.kind {
            TokKind::Start if t.local(xml) == b"mergeCells" => in_merge = true,
            TokKind::End if t.local(xml) == b"mergeCells" => break,
            TokKind::Start | TokKind::Empty if in_merge && t.local(xml) == b"mergeCell" => {
                if let Some(r) = t.attr(xml, b"ref").and_then(|v| Range::parse(&unescape(v))) {
                    out.push(r);
                }
            }
            _ => {}
        }
    }
    out
}

fn overlaps(a: &Range, b: &Range) -> bool {
    a.first.row <= b.last.row && b.first.row <= a.last.row && a.first.col <= b.last.col && b.first.col <= a.last.col
}

impl Workbook {
    /// Render pending cell edits, then rewrite worksheet `sheet`'s XML with
    /// `f`. Returns whether the part changed.
    pub(crate) fn edit_sheet_part(
        &mut self,
        sheet: &str,
        f: impl FnOnce(&[u8]) -> Result<Option<Vec<u8>>>,
    ) -> Result<bool> {
        self.flush()?;
        let i = self.sheet_idx(sheet)?;
        if self.sheets[i].kind != SheetKind::Worksheet {
            return Err(Error::NotAWorksheet(sheet.to_string()));
        }
        let part = self.sheets[i].part.clone().ok_or_else(|| Error::Package(format!("sheet {sheet} has no part")))?;
        let xml = self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))?;
        match f(&xml)? {
            Some(nx) if nx != xml => {
                self.pkg.write(&part, nx);
                self.loaded.remove(&i);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Raw XML of worksheet `sheet` with pending edits rendered.
    pub fn sheet_xml(&mut self, sheet: &str) -> Result<Vec<u8>> {
        self.flush()?;
        let i = self.sheet_idx(sheet)?;
        let part = self.sheets[i].part.clone().ok_or_else(|| Error::Package(format!("sheet {sheet} has no part")))?;
        self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))
    }

    /// Set the width (characters) or visibility of columns `c1..=c2` (1-based).
    pub fn set_columns(&mut self, sheet: &str, c1: u32, c2: u32, ch: &ColChange) -> Result<bool> {
        if c1 == 0 || c2 < c1 || c2 > crate::cellref::MAX_COL {
            return Err(Error::InvalidRef(format!("bad column span {c1}..{c2}")));
        }
        if let Some(Some(w)) = ch.width {
            if !(0.0..=255.0).contains(&w) || !w.is_finite() {
                return Err(Error::Refused(format!("column width {w} is out of range (0 to 255 characters)")));
            }
        }
        self.edit_sheet_part(sheet, |xml| {
            let (prefix, kids, _) = root_children(xml)?;
            let cur = kids.iter().find(|k| k.local == b"cols").map(|k| &xml[k.start..k.end]);
            let new = edit_cols(cur, &prefix, c1, c2, ch)?;
            set_child(xml, b"cols", new.as_deref())
        })
    }

    /// Freeze panes so that rows above and columns left of `top_left` stay
    /// visible (None, or A1, unfreezes).
    pub fn freeze_panes(&mut self, sheet: &str, top_left: Option<CellRef>) -> Result<bool> {
        self.edit_sheet_part(sheet, |xml| {
            let (prefix, kids, _) = root_children(xml)?;
            let cur = kids.iter().find(|k| k.local == b"sheetViews").map(|k| &xml[k.start..k.end]);
            if cur.is_none() && top_left.filter(|c| c.row > 1 || c.col > 1).is_none() {
                return Ok(None);
            }
            let new = freeze_views(cur, &prefix, top_left)?;
            set_child(xml, b"sheetViews", Some(&new))
        })
    }

    /// Merged ranges on a worksheet (pending edits rendered).
    pub fn merged(&mut self, sheet: &str) -> Result<Vec<Range>> {
        Ok(merged_ranges(&self.sheet_xml(sheet)?))
    }

    /// Merge `range`. Refused when it overlaps an existing merge or a table.
    /// Cells other than the top-left one must be empty: Excel keeps only the
    /// top-left value, so the caller clears the others first (and says so).
    pub fn merge(&mut self, sheet: &str, range: Range) -> Result<()> {
        if range.first == range.last {
            return Err(Error::Refused(format!("{} is a single cell; give a range to merge", range.to_a1())));
        }
        let si = self.sheet_idx(sheet)?;
        for t in self.tables()?.iter().filter(|t| t.sheet == si) {
            if overlaps(&t.range, &range) {
                return Err(Error::Refused(format!(
                    "{} overlaps table {} ({}); Excel does not allow merged cells in a table",
                    range.to_a1(),
                    t.display_name,
                    t.range.to_a1()
                )));
            }
        }
        let current = self.merged(sheet)?;
        if let Some(m) = current.iter().find(|m| overlaps(m, &range)) {
            if *m == range {
                return Ok(());
            }
            return Err(Error::Refused(format!(
                "{} overlaps the merged range {}; unmerge it first",
                range.to_a1(),
                m.to_a1()
            )));
        }
        let lost: Vec<String> = self
            .cells_in(sheet, range)?
            .into_iter()
            .filter(|(c, cell)| *c != range.first && (cell.formula.is_some() || cell.value != crate::CellValue::Empty))
            .map(|(c, _)| c.to_a1())
            .collect();
        if !lost.is_empty() {
            return Err(Error::Refused(format!(
                "merging {} would discard the values in {} (Excel keeps only the top-left cell); clear them first",
                range.to_a1(),
                lost.join(", ")
            )));
        }
        self.edit_sheet_part(sheet, |xml| {
            let (prefix, kids, _) = root_children(xml)?;
            let el = format!("<{prefix}mergeCell ref=\"{}\"/>", escape(&range.to_a1()));
            match kids.iter().find(|k| k.local == b"mergeCells") {
                Some(k) => {
                    let cur = &xml[k.start..k.end];
                    let close = memchr::memmem::rfind(cur, b"</").map(|p| k.start + p);
                    let n = current.len() + 1;
                    let new = match close {
                        Some(c) => {
                            let mut x = splice(xml, c, c, el.as_bytes());
                            x = set_count(&x, k.start, n)?;
                            x
                        }
                        None => {
                            // <mergeCells/>
                            let rep = format!("<{prefix}mergeCells count=\"1\">{el}</{prefix}mergeCells>");
                            splice(xml, k.start, k.end, rep.as_bytes())
                        }
                    };
                    Ok(Some(new))
                }
                None => {
                    let new = format!("<{prefix}mergeCells count=\"1\">{el}</{prefix}mergeCells>");
                    set_child(xml, b"mergeCells", Some(new.as_bytes()))
                }
            }
        })?;
        Ok(())
    }

    /// Unmerge every merged range inside `range` (or containing it). Returns the
    /// ranges that were unmerged; values stay in the top-left cells.
    pub fn unmerge(&mut self, sheet: &str, range: Range) -> Result<Vec<Range>> {
        let mut removed = vec![];
        self.edit_sheet_part(sheet, |xml| {
            let (prefix, kids, _) = root_children(xml)?;
            let Some(k) = kids.iter().find(|k| k.local == b"mergeCells") else { return Ok(None) };
            let cur = &xml[k.start..k.end];
            let mut keep = vec![];
            let mut tz = Tokenizer::new(cur);
            while let Some(t) = tz.next_tok()? {
                if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(cur) == b"mergeCell" {
                    let end = if t.kind == TokKind::Start {
                        tz.skip_to_end()?;
                        tz.position()
                    } else {
                        t.end
                    };
                    let r = t.attr(cur, b"ref").and_then(|v| Range::parse(&unescape(v)));
                    match r {
                        Some(r) if overlaps(&r, &range) => removed.push(r),
                        _ => keep.push(cur[t.start..end].to_vec()),
                    }
                }
            }
            if removed.is_empty() {
                return Ok(None);
            }
            if keep.is_empty() {
                return Ok(Some(splice(xml, k.start, k.end, b"")));
            }
            let mut el = format!("<{prefix}mergeCells count=\"{}\">", keep.len()).into_bytes();
            for x in keep {
                el.extend(x);
            }
            el.extend(format!("</{prefix}mergeCells>").into_bytes());
            Ok(Some(splice(xml, k.start, k.end, &el)))
        })?;
        Ok(removed)
    }
}

/// Set `count` on the element whose open tag starts at `at`.
fn set_count(xml: &[u8], at: usize, n: usize) -> Result<Vec<u8>> {
    let mut tz = Tokenizer::at(xml, at);
    let t = tz.next_tok()?.ok_or_else(|| Error::Xml("element".into()))?;
    match t.attr(xml, b"count") {
        Some(v) => {
            let o = v.as_ptr() as usize - xml.as_ptr() as usize;
            Ok(splice(xml, o, o + v.len(), n.to_string().as_bytes()))
        }
        None => Ok(xml.to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cols_split_and_insert() {
        let cur = br#"<cols><col min="1" max="5" width="12" style="3" customWidth="1"/><col min="8" max="8" width="20" customWidth="1"/></cols>"#;
        let ch = ColChange { width: Some(Some(30.0)), hidden: None };
        let out = edit_cols(Some(cur), "", 3, 6, &ch).unwrap().unwrap();
        let s = String::from_utf8(out).unwrap();
        assert_eq!(
            s,
            r#"<cols><col min="1" max="2" width="12" style="3" customWidth="1"/><col min="3" max="5" width="30" style="3" customWidth="1"/><col min="6" max="6" width="30" customWidth="1"/><col min="8" max="8" width="20" customWidth="1"/></cols>"#
        );
        // Untouched records keep their bytes; reset drops a width-only record.
        let reset = ColChange { width: Some(None), hidden: None };
        let s = String::from_utf8(edit_cols(Some(cur), "", 8, 8, &reset).unwrap().unwrap()).unwrap();
        assert_eq!(s, r#"<cols><col min="1" max="5" width="12" style="3" customWidth="1"/></cols>"#);
        assert!(edit_cols(None, "", 2, 2, &reset).unwrap().is_none());
    }

    #[test]
    fn child_goes_in_schema_order() {
        let x = br#"<worksheet><dimension ref="A1"/><sheetData/><pageMargins left="1"/></worksheet>"#;
        let out = set_child(x, b"mergeCells", Some(b"<mergeCells/>")).unwrap().unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            r#"<worksheet><dimension ref="A1"/><sheetData/><mergeCells/><pageMargins left="1"/></worksheet>"#
        );
        let out = set_child(x, b"cols", Some(b"<cols/>")).unwrap().unwrap();
        assert!(String::from_utf8(out).unwrap().contains("<dimension ref=\"A1\"/><cols/><sheetData/>"));
    }

    #[test]
    fn freeze_and_unfreeze() {
        let v = br#"<sheetViews><sheetView tabSelected="1" workbookViewId="0"><selection activeCell="C3" sqref="C3"/></sheetView></sheetViews>"#;
        let f = String::from_utf8(freeze_views(Some(v), "", Some(CellRef { row: 2, col: 2 })).unwrap()).unwrap();
        assert_eq!(
            f,
            r#"<sheetViews><sheetView tabSelected="1" workbookViewId="0"><pane xSplit="1" ySplit="1" topLeftCell="B2" activePane="bottomRight" state="frozen"/><selection pane="bottomRight" activeCell="B2" sqref="B2"/></sheetView></sheetViews>"#
        );
        let u = String::from_utf8(freeze_views(Some(f.as_bytes()), "", None).unwrap()).unwrap();
        assert_eq!(u, r#"<sheetViews><sheetView tabSelected="1" workbookViewId="0"/></sheetViews>"#);
    }
}
