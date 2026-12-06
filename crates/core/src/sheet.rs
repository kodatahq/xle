//! Worksheet index and surgical cell edits.
//!
//! A worksheet part is scanned once to record the byte span of every `<row>`
//! and `<c>` element inside `<sheetData>`. Reads parse a single cell's bytes.
//! On save, edits are applied as byte splices: everything outside the edited
//! cells (including the rest of `<sheetData>`, conditional formats, data
//! validations, extLst, etc.) is copied unchanged.

use crate::cellref::{parse_a1, CellRef, Range};
use crate::error::{Error, Result};
use crate::formula::shift_formula;
use crate::xml::{
    collect_text, decode_xstring, encode_xstring, escape_text as escape, prefix_of, unescape, Tok, TokKind, Tokenizer,
};
use std::collections::{BTreeMap, HashMap};

/// A cell's value as stored in the file (the cached result for formula cells).
#[derive(Debug, Clone, PartialEq)]
pub enum CellValue {
    Empty,
    Number(f64),
    String(String),
    Bool(bool),
    /// An error value such as `#N/A` or `#DIV/0!`.
    Error(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub value: CellValue,
    /// Formula text without the leading `=`.
    pub formula: Option<String>,
    /// Index into `cellXfs` in styles.xml.
    pub style: Option<u32>,
}

impl Cell {
    pub fn empty() -> Self {
        Cell { value: CellValue::Empty, formula: None, style: None }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Edit {
    Value(CellValue),
    Formula(String),
    Clear,
    /// Replacement XML for an existing cell (used to expand shared formulas).
    Raw(Vec<u8>),
    /// New cached result for an existing formula cell; the `<f>` element is kept as is.
    Cached(CellValue),
    /// A new formula together with its computed result.
    FormulaCached(String, CellValue),
    /// A new single-cell array formula (`<f t="array" ref="A1">`, Ctrl+Shift+Enter in Excel): its ranges are
    /// evaluated as arrays by every reader, where a plain `<f>` gets implicit intersection.
    ArrayFormula(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum FKind {
    None,
    Normal,
    SharedMaster(u32),
    SharedChild(u32),
    Array,
}

#[derive(Debug, Clone)]
struct CellSpan {
    col: u32,
    start: usize,
    end: usize,
    fkind: FKind,
}

#[derive(Debug, Clone)]
struct RowSpan {
    row: u32,
    start: usize,
    end: usize,
    /// Offset of `</row>` (or of `/>` for a self-closing row).
    close_start: usize,
    self_closing: bool,
    style: Option<u32>,
    /// Offset just past the `<row ...>` open tag.
    open_end: usize,
}

#[derive(Debug, Clone, Default)]
struct SheetDataSpan {
    close_start: usize,
    self_closing: bool,
    end: usize,
}

pub(crate) struct SheetIndex {
    pub(crate) xml: Vec<u8>,
    prefix: Vec<u8>,
    sd: SheetDataSpan,
    rows: Vec<RowSpan>,
    rows_sorted: bool,
    dimension: Option<(usize, usize)>,
    cols: Vec<(u32, u32, u32)>,
    /// Array formula and data table ranges: (master, range, is an array formula).
    arrays: Vec<(CellRef, Range, bool)>,
    /// si -> (master cell, formula text)
    shared: HashMap<u32, (CellRef, String)>,
    /// Formula kind of every cell that has an `<f>` element. Cell spans are
    /// not stored (that would cost ~32 bytes per cell); rows are re-tokenized
    /// on demand instead.
    formulas: HashMap<CellRef, FKind>,
    pub(crate) edits: BTreeMap<CellRef, Edit>,
    /// Pending style changes (cellXfs index), independent of value edits.
    pub(crate) restyle: BTreeMap<CellRef, u32>,
}

fn parse_u32(v: &[u8]) -> Option<u32> {
    std::str::from_utf8(v).ok()?.trim().parse().ok()
}

fn offset_in(buf: &[u8], s: &[u8]) -> usize {
    s.as_ptr() as usize - buf.as_ptr() as usize
}

fn is_true(v: Option<&[u8]>) -> bool {
    matches!(v, Some(b"1") | Some(b"true"))
}

impl SheetIndex {
    pub(crate) fn build(xml: Vec<u8>) -> Result<Self> {
        let mut idx = SheetIndex {
            xml,
            prefix: vec![],
            sd: SheetDataSpan::default(),
            rows: vec![],
            rows_sorted: true,
            dimension: None,
            cols: vec![],
            arrays: vec![],
            shared: HashMap::new(),
            formulas: HashMap::new(),
            edits: BTreeMap::new(),
            restyle: BTreeMap::new(),
        };
        idx.scan()?;
        Ok(idx)
    }

    fn scan(&mut self) -> Result<()> {
        let xml = &self.xml;
        let mut tz = Tokenizer::new(xml);
        let mut found = false;
        // Header: everything before <sheetData>.
        while let Some(t) = tz.next_tok()? {
            if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
                continue;
            }
            match t.local(xml) {
                b"worksheet" => self.prefix = prefix_of(t.qname(xml)).to_vec(),
                b"dimension" => {
                    if let Some(v) = t.attr(xml, b"ref") {
                        let o = offset_in(xml, v);
                        self.dimension = Some((o, o + v.len()));
                    }
                }
                b"col" => {
                    if let (Some(mn), Some(mx), Some(st)) = (
                        t.attr(xml, b"min").and_then(parse_u32),
                        t.attr(xml, b"max").and_then(parse_u32),
                        t.attr(xml, b"style").and_then(parse_u32),
                    ) {
                        self.cols.push((mn, mx, st));
                    }
                }
                b"sheetData" => {
                    found = true;
                    if t.kind == TokKind::Empty {
                        self.sd = SheetDataSpan { close_start: t.end - 2, self_closing: true, end: t.end };
                        return Ok(());
                    }
                    break;
                }
                _ => {}
            }
        }
        if !found {
            return Err(Error::Xml("worksheet has no <sheetData>".into()));
        }
        // sheetData body.
        let mut next_row = 1u32;
        let mut cur: Option<RowSpan> = None;
        let mut next_col = 1u32;
        let mut prev_row = 0u32;
        while let Some(t) = tz.next_tok()? {
            match t.kind {
                TokKind::Start | TokKind::Empty => match t.local(xml) {
                    b"row" => {
                        let r = t.attr(xml, b"r").and_then(parse_u32).unwrap_or(next_row);
                        next_row = r + 1;
                        next_col = 1;
                        if r <= prev_row {
                            self.rows_sorted = false;
                        }
                        prev_row = r;
                        let style = if is_true(t.attr(xml, b"customFormat")) {
                            t.attr(xml, b"s").and_then(parse_u32)
                        } else {
                            None
                        };
                        let rs = RowSpan {
                            row: r,
                            start: t.start,
                            end: t.end,
                            close_start: t.end - 2,
                            self_closing: t.kind == TokKind::Empty,
                            style,
                            open_end: t.end,
                        };
                        if t.kind == TokKind::Empty {
                            self.rows.push(rs);
                        } else {
                            cur = Some(rs);
                        }
                    }
                    b"c" => {
                        let row = cur.as_ref().map(|r| r.row).ok_or_else(|| Error::Xml("<c> outside <row>".into()))?;
                        let col = t.attr(xml, b"r").and_then(|v| parse_a1(v).map(|c| c.col)).unwrap_or(next_col);
                        next_col = col + 1;
                        if t.kind == TokKind::Start {
                            let at = CellRef { row, col };
                            let fk = scan_cell_body(&mut tz, xml, at, &mut self.arrays, &mut self.shared)?;
                            if fk != FKind::None {
                                self.formulas.insert(at, fk);
                            }
                        }
                    }
                    _ => {
                        if t.kind == TokKind::Start {
                            tz.skip_to_end()?;
                        }
                    }
                },
                TokKind::End => match t.local(xml) {
                    b"row" => {
                        if let Some(mut r) = cur.take() {
                            r.close_start = t.start;
                            r.end = t.end;
                            self.rows.push(r);
                        }
                    }
                    b"sheetData" => {
                        self.sd = SheetDataSpan { close_start: t.start, self_closing: false, end: t.end };
                        if !self.rows_sorted {
                            self.rows.sort_by_key(|r| r.row);
                        }
                        return Ok(());
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        Err(Error::Xml("unterminated <sheetData>".into()))
    }

    fn find_row(&self, row: u32) -> std::result::Result<usize, usize> {
        self.rows.binary_search_by_key(&row, |r| r.row)
    }

    /// Tokenize one row and return its cells sorted by column.
    fn row_cells(&self, r: &RowSpan) -> Result<Vec<CellSpan>> {
        let mut out = vec![];
        if r.self_closing {
            return Ok(out);
        }
        let xml = &self.xml;
        let mut tz = Tokenizer::at(xml, r.open_end);
        let mut next_col = 1u32;
        while tz.position() < r.close_start {
            let t = match tz.next_tok()? {
                Some(t) => t,
                None => break,
            };
            if !matches!(t.kind, TokKind::Start | TokKind::Empty) {
                continue;
            }
            let is_c = t.local(xml) == b"c";
            let end = if t.kind == TokKind::Start {
                tz.skip_to_end()?;
                tz.position()
            } else {
                t.end
            };
            if is_c {
                let col = t.attr(xml, b"r").and_then(|v| parse_a1(v).map(|c| c.col)).unwrap_or(next_col);
                next_col = col + 1;
                let fkind = self.formulas.get(&CellRef { row: r.row, col }).copied().unwrap_or(FKind::None);
                out.push(CellSpan { col, start: t.start, end, fkind });
            }
        }
        if out.windows(2).any(|w| w[0].col >= w[1].col) {
            out.sort_by_key(|c| c.col);
        }
        Ok(out)
    }

    fn find_cell(&self, at: CellRef) -> Option<CellSpan> {
        let r = &self.rows[self.find_row(at.row).ok()?];
        let cells = self.row_cells(r).ok()?;
        cells.binary_search_by_key(&at.col, |c| c.col).ok().map(|i| cells[i].clone())
    }

    pub(crate) fn dimension(&self) -> Option<Range> {
        let (s, e) = self.dimension?;
        Range::parse(std::str::from_utf8(&self.xml[s..e]).ok()?)
    }

    /// Read a cell (pending edits included).
    pub(crate) fn get(&self, at: CellRef, sst: &dyn Fn(usize) -> Option<String>) -> Result<Cell> {
        let mut c = self.get_unstyled(at, sst)?;
        if let Some(s) = self.restyle.get(&at) {
            c.style = Some(*s);
        }
        Ok(c)
    }

    fn get_unstyled(&self, at: CellRef, sst: &dyn Fn(usize) -> Option<String>) -> Result<Cell> {
        if let Some(e) = self.edits.get(&at) {
            let style = self.find_cell(at).and_then(|c| self.read_cell(&c, at, sst).ok()).and_then(|c| c.style);
            return Ok(match e {
                Edit::Value(v) => Cell { value: v.clone(), formula: None, style },
                Edit::Formula(f) | Edit::ArrayFormula(f) => {
                    Cell { value: CellValue::Empty, formula: Some(f.clone()), style }
                }
                Edit::Clear => Cell { value: CellValue::Empty, formula: None, style },
                Edit::Raw(_) => match self.find_cell(at) {
                    Some(c) => self.read_cell(&c, at, sst)?,
                    None => Cell::empty(),
                },
                Edit::Cached(v) => {
                    let mut c = match self.find_cell(at) {
                        Some(c) => self.read_cell(&c, at, sst)?,
                        None => Cell::empty(),
                    };
                    c.value = v.clone();
                    c
                }
                Edit::FormulaCached(f, v) => Cell { value: v.clone(), formula: Some(f.clone()), style },
            });
        }
        match self.find_cell(at) {
            Some(c) => self.read_cell(&c, at, sst),
            None => Ok(Cell::empty()),
        }
    }

    /// All non-empty cells in row-major order, with pending edits applied.
    pub(crate) fn cells(&self, sst: &dyn Fn(usize) -> Option<String>) -> Result<Vec<(CellRef, Cell)>> {
        let mut out = vec![];
        let mut seen = std::collections::BTreeSet::new();
        for r in &self.rows {
            for c in self.row_cells(r)? {
                let at = CellRef { row: r.row, col: c.col };
                seen.insert(at);
                let cell = if self.edits.contains_key(&at) || self.restyle.contains_key(&at) {
                    self.get(at, sst)?
                } else {
                    self.read_cell(&c, at, sst)?
                };
                if cell.value != CellValue::Empty || cell.formula.is_some() {
                    out.push((at, cell));
                }
            }
        }
        for at in self.edits.keys() {
            if !seen.contains(at) {
                let cell = self.get(*at, sst)?;
                if cell.value != CellValue::Empty || cell.formula.is_some() {
                    out.push((*at, cell));
                }
            }
        }
        out.sort_by_key(|(a, _)| *a);
        Ok(out)
    }

    /// Visit rows in order with their non-empty cells (as stored: pending edits are not applied).
    /// Stops when `f` returns false. Cheap on memory: one row at a time.
    pub(crate) fn for_each_row(
        &self,
        sst: &dyn Fn(usize) -> Option<String>,
        f: &mut dyn FnMut(u32, Vec<(u32, Cell)>) -> bool,
    ) -> Result<()> {
        for r in &self.rows {
            let mut cells = vec![];
            for c in self.row_cells(r)? {
                let cell = self.read_cell(&c, CellRef { row: r.row, col: c.col }, sst)?;
                if cell.value != CellValue::Empty || cell.formula.is_some() {
                    cells.push((c.col, cell));
                }
            }
            if !cells.is_empty() && !f(r.row, cells) {
                break;
            }
        }
        Ok(())
    }

    /// Non-empty cells inside `range`, row-major, with pending edits applied.
    /// Only the rows of the range are tokenized.
    pub(crate) fn cells_in(&self, range: Range, sst: &dyn Fn(usize) -> Option<String>) -> Result<Vec<(CellRef, Cell)>> {
        let mut out = vec![];
        let mut seen = std::collections::BTreeSet::new();
        let start = match self.find_row(range.first.row) {
            Ok(i) | Err(i) => i,
        };
        for r in &self.rows[start..] {
            if r.row > range.last.row {
                break;
            }
            for c in self.row_cells(r)? {
                if c.col < range.first.col || c.col > range.last.col {
                    continue;
                }
                let at = CellRef { row: r.row, col: c.col };
                seen.insert(at);
                let cell = if self.edits.contains_key(&at) || self.restyle.contains_key(&at) {
                    self.get(at, sst)?
                } else {
                    self.read_cell(&c, at, sst)?
                };
                if cell.value != CellValue::Empty || cell.formula.is_some() {
                    out.push((at, cell));
                }
            }
        }
        for at in self.edits.keys().filter(|a| range.contains(**a)) {
            if !seen.contains(at) {
                let cell = self.get(*at, sst)?;
                if cell.value != CellValue::Empty || cell.formula.is_some() {
                    out.push((*at, cell));
                }
            }
        }
        out.sort_by_key(|(a, _)| *a);
        Ok(out)
    }

    /// Style index of every cell element inside `range` (empty cells included),
    /// with pending edits applied. Cells without an `s` attribute are omitted.
    pub(crate) fn styles_in(&self, range: Range, sst: &dyn Fn(usize) -> Option<String>) -> Result<Vec<(CellRef, u32)>> {
        let mut out = BTreeMap::new();
        let start = match self.find_row(range.first.row) {
            Ok(i) | Err(i) => i,
        };
        for r in &self.rows[start..] {
            if r.row > range.last.row {
                break;
            }
            for c in self.row_cells(r)? {
                if c.col < range.first.col || c.col > range.last.col {
                    continue;
                }
                let at = CellRef { row: r.row, col: c.col };
                if let Some(st) = self.read_cell(&c, at, sst)?.style {
                    out.insert(at, st);
                }
            }
        }
        for at in self.edits.keys().chain(self.restyle.keys()).filter(|a| range.contains(**a)) {
            match self.get(*at, sst)?.style {
                Some(st) => out.insert(*at, st),
                None => out.remove(at),
            };
        }
        Ok(out.into_iter().collect())
    }

    /// Number of `<row>` elements and of cells holding a formula.
    pub(crate) fn stats(&self) -> (usize, usize) {
        (self.rows.len(), self.formulas.len())
    }

    /// Row numbers present, in order.
    pub(crate) fn row_numbers(&self) -> impl Iterator<Item = u32> + '_ {
        self.rows.iter().map(|r| r.row)
    }

    /// Byte span of every `<c>` element in the part (ignores pending edits).
    pub(crate) fn cell_spans(&self) -> Result<Vec<(CellRef, usize, usize)>> {
        let mut out = vec![];
        for r in &self.rows {
            for c in self.row_cells(r)? {
                out.push((CellRef { row: r.row, col: c.col }, c.start, c.end));
            }
        }
        Ok(out)
    }

    fn read_cell(&self, span: &CellSpan, at: CellRef, sst: &dyn Fn(usize) -> Option<String>) -> Result<Cell> {
        let xml = &self.xml;
        let mut tz = Tokenizer::at(xml, span.start);
        let t = tz.next_tok()?.ok_or_else(|| Error::Xml("cell".into()))?;
        let typ = t.attr(xml, b"t").unwrap_or(b"n").to_vec();
        let style = t.attr(xml, b"s").and_then(parse_u32);
        let mut raw_v: Option<String> = None;
        let mut inline: Option<String> = None;
        let mut formula: Option<String> = None;
        if t.kind == TokKind::Start {
            let mut depth = 1;
            while let Some(t) = tz.next_tok()? {
                match t.kind {
                    TokKind::Start | TokKind::Empty => {
                        let empty = t.kind == TokKind::Empty;
                        match t.local(xml) {
                            b"v" => raw_v = Some(if empty { String::new() } else { collect_text(&mut tz, xml, &[])? }),
                            b"is" => {
                                inline =
                                    Some(if empty { String::new() } else { collect_text(&mut tz, xml, &[b"rPh"])? })
                            }
                            b"f" => {
                                let text = if empty { String::new() } else { collect_text(&mut tz, xml, &[])? };
                                formula = Some(if let FKind::SharedChild(si) = span.fkind {
                                    match self.shared.get(&si) {
                                        Some((m, f)) => {
                                            shift_formula(f, at.row as i64 - m.row as i64, at.col as i64 - m.col as i64)
                                        }
                                        None => text,
                                    }
                                } else {
                                    text
                                });
                            }
                            _ => {
                                if !empty {
                                    depth += 1;
                                }
                            }
                        }
                    }
                    TokKind::End => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        let value = match typ.as_slice() {
            b"s" => match raw_v.as_deref().and_then(|v| v.trim().parse::<usize>().ok()) {
                Some(i) => CellValue::String(sst(i).unwrap_or_default()),
                None => CellValue::Empty,
            },
            b"inlineStr" => CellValue::String(decode_xstring(&inline.unwrap_or_default()).into_owned()),
            b"str" => match raw_v {
                Some(v) => CellValue::String(decode_xstring(&v).into_owned()),
                None => CellValue::Empty,
            },
            b"b" => match raw_v.as_deref().map(str::trim) {
                Some("1") | Some("true") => CellValue::Bool(true),
                Some(_) => CellValue::Bool(false),
                None => CellValue::Empty,
            },
            b"e" => raw_v.map(CellValue::Error).unwrap_or(CellValue::Empty),
            _ => match raw_v.as_deref().map(str::trim) {
                Some("") | None => CellValue::Empty,
                Some(v) => v.parse::<f64>().map(CellValue::Number).unwrap_or_else(|_| CellValue::String(v.to_string())),
            },
        };
        Ok(Cell { value, formula: formula.filter(|f| !f.is_empty()), style })
    }

    /// Check that `at` may be edited, and queue extra edits needed to keep the
    /// sheet consistent (expanding a shared formula whose master is overwritten).
    pub(crate) fn prepare_edit(&mut self, at: CellRef) -> Result<()> {
        for (master, range, _) in &self.arrays {
            if range.contains(at) {
                let single = range.first == range.last && *master == at;
                if !single {
                    return Err(Error::ArrayFormula(at.to_a1(), range.to_a1()));
                }
            }
        }
        let fk = self.formulas.get(&at).copied();
        if let Some(FKind::SharedMaster(si)) = fk {
            self.expand_shared(si, at)?;
        }
        Ok(())
    }

    /// Rewrite every dependent of shared formula `si` as a standalone formula.
    fn expand_shared(&mut self, si: u32, master_at: CellRef) -> Result<()> {
        let (m, text) = match self.shared.get(&si) {
            Some(x) => x.clone(),
            None => return Ok(()),
        };
        let mut raws = vec![];
        let mut children: Vec<CellRef> =
            self.formulas.iter().filter(|(_, k)| **k == FKind::SharedChild(si)).map(|(at, _)| *at).collect();
        children.sort();
        for at in children {
            if at == master_at || self.edits.contains_key(&at) {
                continue;
            }
            if let Some(c) = self.find_cell(at) {
                let f = shift_formula(&text, at.row as i64 - m.row as i64, at.col as i64 - m.col as i64);
                raws.push((at, self.rewrite_formula(&c, &f)?));
            }
        }
        for (at, raw) in raws {
            self.edits.insert(at, Edit::Raw(raw));
        }
        self.shared.remove(&si);
        Ok(())
    }

    /// Copy a cell element, replacing its `<f>` child with a plain formula.
    fn rewrite_formula(&self, c: &CellSpan, formula: &str) -> Result<Vec<u8>> {
        let xml = &self.xml;
        let mut tz = Tokenizer::at(xml, c.start);
        let mut out = Vec::with_capacity(c.end - c.start + formula.len());
        let mut last = c.start;
        while tz.position() < c.end {
            let t = match tz.next_tok()? {
                Some(t) => t,
                None => break,
            };
            if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(xml) == b"f" {
                let end = if t.kind == TokKind::Start {
                    tz.skip_to_end()?;
                    tz.position()
                } else {
                    t.end
                };
                out.extend_from_slice(&xml[last..t.start]);
                let q = t.qname(xml);
                out.extend_from_slice(b"<");
                out.extend_from_slice(q);
                out.extend_from_slice(b">");
                out.extend_from_slice(escape(formula).as_bytes());
                out.extend_from_slice(b"</");
                out.extend_from_slice(q);
                out.extend_from_slice(b">");
                last = end;
            }
        }
        out.extend_from_slice(&xml[last..c.end]);
        Ok(out)
    }

    fn style_for_new(&self, at: CellRef) -> Option<u32> {
        if let Ok(i) = self.find_row(at.row) {
            if let Some(s) = self.rows[i].style {
                return Some(s);
            }
        }
        self.cols.iter().find(|(mn, mx, _)| at.col >= *mn && at.col <= *mx).map(|c| c.2)
    }

    /// The style a cell shows: pending style, its own `s`, else its row's or column's default.
    pub(crate) fn effective_style(&self, at: CellRef) -> Option<u32> {
        if let Some(s) = self.restyle.get(&at) {
            return Some(*s);
        }
        if let Some(c) = self.find_cell(at) {
            if let Ok((Some(s), _)) = self.existing_attrs(&c) {
                return s.parse().ok();
            }
            return None;
        }
        self.style_for_new(at)
    }

    fn existing_attrs(&self, c: &CellSpan) -> Result<(Option<String>, Option<String>)> {
        let mut tz = Tokenizer::at(&self.xml, c.start);
        let t = tz.next_tok()?.ok_or_else(|| Error::Xml("cell".into()))?;
        let s = t.attr(&self.xml, b"s").map(|v| String::from_utf8_lossy(v).into_owned());
        let ph = t.attr(&self.xml, b"ph").map(|v| String::from_utf8_lossy(v).into_owned());
        Ok((s, ph))
    }

    fn cell_xml(&self, at: CellRef, edit: &Edit, existing: Option<&CellSpan>) -> Result<Option<Vec<u8>>> {
        if let Edit::Raw(r) = edit {
            return Ok(Some(r.clone()));
        }
        if let Edit::Cached(v) = edit {
            if let Some(c) = existing {
                return Ok(Some(with_cached_value(&self.xml[c.start..c.end], v, &self.prefix)?));
            }
            // A member cell of an array formula range that the file does not list yet.
            let p = String::from_utf8_lossy(&self.prefix).into_owned();
            let mut attrs = format!(" r=\"{}\"", at.to_a1());
            if let Some(s) = self.style_for_new(at) {
                attrs.push_str(&format!(" s=\"{s}\""));
            }
            let (t, val) = cached_parts(v, &p);
            return Ok(Some(format!("<{p}c{attrs}{t}>{val}</{p}c>").into_bytes()));
        }
        let (style, ph) = match existing {
            Some(c) => self.existing_attrs(c)?,
            None => (self.style_for_new(at).map(|s| s.to_string()), None),
        };
        let p = String::from_utf8_lossy(&self.prefix).into_owned();
        let mut attrs = format!(" r=\"{}\"", at.to_a1());
        if let Some(s) = &style {
            attrs.push_str(&format!(" s=\"{s}\""));
        }
        if let Some(ph) = &ph {
            attrs.push_str(&format!(" ph=\"{ph}\""));
        }
        let body = match edit {
            Edit::Clear => {
                if style.is_none() {
                    return Ok(None);
                }
                return Ok(Some(format!("<{p}c{attrs}/>").into_bytes()));
            }
            Edit::Value(CellValue::Empty) => {
                if style.is_none() {
                    return Ok(None);
                }
                return Ok(Some(format!("<{p}c{attrs}/>").into_bytes()));
            }
            Edit::Value(CellValue::Number(n)) => {
                if n.is_finite() {
                    format!("><{p}v>{}</{p}v>", fmt_number(*n))
                } else {
                    format!(" t=\"e\"><{p}v>#NUM!</{p}v>")
                }
            }
            Edit::Value(CellValue::Bool(b)) => format!(" t=\"b\"><{p}v>{}</{p}v>", if *b { 1 } else { 0 }),
            Edit::Value(CellValue::Error(e)) => format!(" t=\"e\"><{p}v>{}</{p}v>", escape(e)),
            Edit::Value(CellValue::String(s)) => {
                let enc = encode_xstring(s);
                let sp = if needs_preserve(s) { " xml:space=\"preserve\"" } else { "" };
                format!(" t=\"inlineStr\"><{p}is><{p}t{sp}>{}</{p}t></{p}is>", escape(&enc))
            }
            Edit::Formula(f) => format!("><{p}f>{}</{p}f>", escape(f.strip_prefix('=').unwrap_or(f))),
            Edit::ArrayFormula(f) => {
                format!("><{p}f t=\"array\" ref=\"{}\">{}</{p}f>", at.to_a1(), escape(f.strip_prefix('=').unwrap_or(f)))
            }
            Edit::FormulaCached(f, v) => {
                let (t, val) = cached_parts(v, &p);
                format!("{t}><{p}f>{}</{p}f>{val}", escape(f.strip_prefix('=').unwrap_or(f)))
            }
            Edit::Raw(_) | Edit::Cached(_) => unreachable!(),
        };
        Ok(Some(format!("<{p}c{attrs}{body}</{p}c>").into_bytes()))
    }

    /// Apply pending edits and return the new worksheet XML. Returns None if
    /// there is nothing to change.
    /// A cell's new XML: the edit (if any), then the pending style (if any).
    fn cell_out(&self, at: CellRef, e: Option<&Edit>, existing: Option<&CellSpan>) -> Result<Option<Vec<u8>>> {
        let base = match e {
            Some(e) => self.cell_xml(at, e, existing)?,
            None => existing.map(|c| self.xml[c.start..c.end].to_vec()),
        };
        let Some(s) = self.restyle.get(&at) else { return Ok(base) };
        let p = String::from_utf8_lossy(&self.prefix).into_owned();
        Ok(Some(match base {
            Some(b) => with_style_attr(&b, *s)?,
            None => format!("<{p}c r=\"{}\" s=\"{s}\"/>", at.to_a1()).into_bytes(),
        }))
    }

    pub(crate) fn render(&self) -> Result<Option<Vec<u8>>> {
        if self.edits.is_empty() && self.restyle.is_empty() {
            return Ok(None);
        }
        let p = String::from_utf8_lossy(&self.prefix).into_owned();
        let mut splices: Vec<(usize, usize, Vec<u8>)> = vec![];
        let mut sd_tail: Vec<u8> = vec![]; // rows appended to a self-closing <sheetData/>
        let mut dim = self.dimension();
        let mut dim_changed = false;

        // Group edits by row.
        let mut keys: std::collections::BTreeSet<CellRef> = self.edits.keys().copied().collect();
        keys.extend(self.restyle.keys().copied());
        let mut by_row: BTreeMap<u32, Vec<(CellRef, Option<&Edit>)>> = BTreeMap::new();
        for at in keys {
            by_row.entry(at.row).or_default().push((at, self.edits.get(&at)));
        }
        for (row, edits) in by_row {
            for (at, e) in &edits {
                if e.is_some_and(|e| !matches!(e, Edit::Clear | Edit::Value(CellValue::Empty))) {
                    if let Some(d) = &mut dim {
                        if !d.contains(*at) {
                            d.extend(*at);
                            dim_changed = true;
                        }
                    }
                }
            }
            match self.find_row(row) {
                Ok(ri) => {
                    let r = &self.rows[ri];
                    if r.self_closing {
                        let mut cells = vec![];
                        for (at, e) in &edits {
                            if let Some(x) = self.cell_out(*at, *e, None)? {
                                cells.extend(x);
                            }
                        }
                        if !cells.is_empty() {
                            let mut rep = b">".to_vec();
                            rep.extend(cells);
                            rep.extend(format!("</{p}row>").into_bytes());
                            splices.push((r.close_start, r.end, rep));
                        }
                        continue;
                    }
                    let row_cells = self.row_cells(r)?;
                    for (at, e) in &edits {
                        match row_cells.binary_search_by_key(&at.col, |c| c.col) {
                            Ok(ci) => {
                                let c = &row_cells[ci];
                                let rep = self.cell_out(*at, *e, Some(c))?.unwrap_or_default();
                                splices.push((c.start, c.end, rep));
                            }
                            Err(ci) => {
                                if let Some(x) = self.cell_out(*at, *e, None)? {
                                    let pos = row_cells.get(ci).map(|c| c.start).unwrap_or(r.close_start);
                                    splices.push((pos, pos, x));
                                }
                            }
                        }
                    }
                }
                Err(ri) => {
                    let mut cells = vec![];
                    for (at, e) in &edits {
                        if let Some(x) = self.cell_out(*at, *e, None)? {
                            cells.extend(x);
                        }
                    }
                    if cells.is_empty() {
                        continue;
                    }
                    let mut rx = format!("<{p}row r=\"{row}\">").into_bytes();
                    rx.extend(cells);
                    rx.extend(format!("</{p}row>").into_bytes());
                    if self.sd.self_closing {
                        sd_tail.extend(rx);
                    } else {
                        let pos = self.rows.get(ri).map(|r| r.start).unwrap_or(self.sd.close_start);
                        splices.push((pos, pos, rx));
                    }
                }
            }
        }
        if self.sd.self_closing && !sd_tail.is_empty() {
            let mut rep = b">".to_vec();
            rep.extend(sd_tail);
            rep.extend(format!("</{p}sheetData>").into_bytes());
            splices.push((self.sd.close_start, self.sd.end, rep));
        }
        if dim_changed {
            if let (Some((s, e)), Some(d)) = (self.dimension, dim) {
                splices.push((s, e, d.to_a1().into_bytes()));
            }
        }
        splices.sort_by_key(|s| (s.0, s.1));
        let extra: usize = splices.iter().map(|s| s.2.len()).sum();
        let mut out = Vec::with_capacity(self.xml.len() + extra);
        let mut last = 0;
        for (s, e, rep) in splices {
            out.extend_from_slice(&self.xml[last..s]);
            out.extend_from_slice(&rep);
            last = e;
        }
        out.extend_from_slice(&self.xml[last..]);
        Ok(Some(out))
    }

    pub(crate) fn touches_formulas(&self) -> bool {
        self.edits.iter().any(|(at, e)| match e {
            Edit::Cached(_) => false,
            Edit::Formula(_) | Edit::FormulaCached(..) | Edit::ArrayFormula(_) | Edit::Raw(_) => true,
            _ => self.formulas.contains_key(at),
        })
    }

    /// Record a computed result for the formula cell at `at` (existing in the
    /// file or pending). Array formula cells are refused.
    pub(crate) fn set_cached(&mut self, at: CellRef, v: CellValue) -> Result<()> {
        for (_, range, is_array) in &self.arrays {
            if range.contains(at) {
                if !*is_array {
                    return Err(Error::ArrayFormula(at.to_a1(), range.to_a1()));
                }
                // An array formula's master or member cell: only its cached value changes.
                let new = match self.edits.get(&at) {
                    Some(Edit::Raw(r)) => Edit::Raw(with_cached_value(r, &v, &self.prefix)?),
                    _ => Edit::Cached(v),
                };
                self.edits.insert(at, new);
                return Ok(());
            }
        }
        let new = match self.edits.get(&at) {
            Some(Edit::Formula(f)) | Some(Edit::FormulaCached(f, _)) => Edit::FormulaCached(f.clone(), v),
            Some(Edit::ArrayFormula(_)) => return Err(Error::ArrayFormula(at.to_a1(), at.to_a1())),
            Some(Edit::Raw(r)) => Edit::Raw(with_cached_value(r, &v, &self.prefix)?),
            Some(Edit::Cached(_)) | None => {
                if !self.formulas.contains_key(&at) {
                    return Err(Error::Xml(format!("{} has no formula", at.to_a1())));
                }
                Edit::Cached(v)
            }
            Some(_) => return Err(Error::Xml(format!("{} has no formula", at.to_a1()))),
        };
        self.edits.insert(at, new);
        Ok(())
    }

    /// Turn the single-cell array formula at `at` into a dynamic-array formula over `range`: `cm`
    /// (cell metadata index of the dynamic-array entry) on `<c>`, `ref` on `<f>`. Every other byte of
    /// the cell is kept. A formula that is already a dynamic array (has `cm`) is resized.
    pub(crate) fn make_spill(&mut self, at: CellRef, range: Range, cm: u32) -> Result<()> {
        let Some(pos) = self
            .arrays
            .iter()
            .position(|a| a.0 == at && a.2 && ((a.1.first == at && a.1.last == at) || self.has_cell_metadata(at)))
        else {
            return Err(Error::Refused(format!("{} is not a single-cell array formula", at.to_a1())));
        };
        let span = self.find_cell(at).ok_or_else(|| Error::Xml(format!("no cell at {}", at.to_a1())))?;
        let cell = match self.edits.get(&at) {
            None => self.xml[span.start..span.end].to_vec(),
            Some(Edit::Cached(v)) => with_cached_value(&self.xml[span.start..span.end], v, &self.prefix)?,
            Some(_) => return Err(Error::Refused(format!("{} has a pending edit", at.to_a1()))),
        };
        let mut tz = Tokenizer::new(&cell);
        let c = tz.next_tok()?.ok_or_else(|| Error::Xml("empty cell element".into()))?;
        // The <f> start tag's `ref` value.
        let mut f_ref: Option<(usize, usize)> = None;
        while let Some(t) = tz.next_tok()? {
            if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&cell) == b"f" {
                if let Some(v) = t.attr(&cell, b"ref") {
                    let o = offset_in(&cell, v);
                    f_ref = Some((o, o + v.len()));
                }
                break;
            }
        }
        let (rs, re) = f_ref.ok_or_else(|| Error::Xml(format!("{}: array formula without ref", at.to_a1())))?;
        let mut out = Vec::with_capacity(cell.len() + 16);
        let cm_s = cm.to_string();
        match c.attr(&cell, b"cm") {
            Some(old) => {
                let o = offset_in(&cell, old);
                out.extend_from_slice(&cell[..o]);
                out.extend_from_slice(cm_s.as_bytes());
                out.extend_from_slice(&cell[o + old.len()..rs]);
            }
            None => {
                let p = c.attrs.1;
                out.extend_from_slice(&cell[..p]);
                out.extend_from_slice(format!(" cm=\"{cm_s}\"").as_bytes());
                out.extend_from_slice(&cell[p..rs]);
            }
        }
        out.extend_from_slice(range.to_a1().as_bytes());
        out.extend_from_slice(&cell[re..]);
        self.edits.insert(at, Edit::Raw(out));
        self.arrays[pos].1 = range;
        Ok(())
    }

    /// Does the cell at `at` carry cell metadata (`cm`), as Excel 365 marks a dynamic-array (spilling)
    /// formula? Pending raw edits are read; other pending edits count as no.
    pub(crate) fn has_cell_metadata(&self, at: CellRef) -> bool {
        let raw;
        let cell: &[u8] = match self.edits.get(&at) {
            Some(Edit::Raw(r)) => r,
            Some(Edit::Cached(_)) | None => match self.find_cell(at) {
                Some(span) => {
                    raw = self.xml[span.start..span.end].to_vec();
                    &raw
                }
                None => return false,
            },
            Some(_) => return false,
        };
        let mut tz = Tokenizer::new(cell);
        matches!(tz.next_tok(), Ok(Some(t)) if t.attr(cell, b"cm").is_some())
    }

    /// Array formulas in the file (`t="array"`): master cell and range.
    pub(crate) fn array_formulas(&self) -> Vec<(CellRef, Range)> {
        self.arrays.iter().filter(|a| a.2).map(|a| (a.0, a.1)).collect()
    }

    /// Formula cells (positions) of this sheet, including pending formula edits.
    pub(crate) fn formula_cells(&self) -> Vec<CellRef> {
        let mut v: Vec<CellRef> = self
            .formulas
            .keys()
            .filter(|at| !matches!(self.edits.get(at), Some(Edit::Value(_)) | Some(Edit::Clear)))
            .copied()
            .chain(
                self.edits
                    .iter()
                    .filter(|(_, e)| matches!(e, Edit::Formula(_) | Edit::FormulaCached(..) | Edit::ArrayFormula(_)))
                    .map(|(a, _)| *a),
            )
            .collect();
        v.sort();
        v.dedup();
        v
    }
}

/// A `<c>` element with its `s` attribute set to `style`.
pub(crate) fn with_style_attr(cell: &[u8], style: u32) -> Result<Vec<u8>> {
    let mut tz = Tokenizer::new(cell);
    let t = tz.next_tok()?.ok_or_else(|| Error::Xml("empty cell element".into()))?;
    let v = style.to_string();
    Ok(match t.attr(cell, b"s") {
        Some(old) => {
            let o = offset_in(cell, old);
            let mut out = cell[..o].to_vec();
            out.extend_from_slice(v.as_bytes());
            out.extend_from_slice(&cell[o + old.len()..]);
            out
        }
        None => {
            let pos = t.start + 1 + t.qname(cell).len();
            let mut out = cell[..pos].to_vec();
            out.extend_from_slice(format!(" s=\"{v}\"").as_bytes());
            out.extend_from_slice(&cell[pos..]);
            out
        }
    })
}

/// `t` attribute and `<v>` element for a cached formula result.
fn cached_parts(v: &CellValue, p: &str) -> (String, String) {
    match v {
        CellValue::Empty => (String::new(), String::new()),
        CellValue::Number(n) if n.is_finite() => (String::new(), format!("<{p}v>{}</{p}v>", fmt_number(*n))),
        CellValue::Number(_) => (" t=\"e\"".into(), format!("<{p}v>#NUM!</{p}v>")),
        CellValue::String(s) => (" t=\"str\"".into(), format!("<{p}v>{}</{p}v>", escape(&encode_xstring(s)))),
        CellValue::Bool(b) => (" t=\"b\"".into(), format!("<{p}v>{}</{p}v>", if *b { 1 } else { 0 })),
        CellValue::Error(e) => (" t=\"e\"".into(), format!("<{p}v>{}</{p}v>", escape(e))),
    }
}

/// Rewrite a `<c>` element's cached result: drop its `t` attribute, `<v>` and
/// `<is>` children; keep every other attribute and child (the `<f>` element
/// byte for byte); add the new `t` and `<v>`.
pub(crate) fn with_cached_value(cell: &[u8], v: &CellValue, prefix: &[u8]) -> Result<Vec<u8>> {
    let p = String::from_utf8_lossy(prefix).into_owned();
    let mut tz = Tokenizer::new(cell);
    let t = tz.next_tok()?.ok_or_else(|| Error::Xml("empty cell".into()))?;
    let q = String::from_utf8_lossy(t.qname(cell)).into_owned();
    let mut attrs = String::new();
    for (k, val) in t.attrs(cell) {
        if k == b"t" {
            continue;
        }
        attrs.push(' ');
        attrs.push_str(&String::from_utf8_lossy(k));
        attrs.push_str("=\"");
        attrs.push_str(&String::from_utf8_lossy(val));
        attrs.push('"');
    }
    let (tattr, vel) = cached_parts(v, &p);
    let mut body = Vec::new();
    if t.kind == TokKind::Start {
        let mut depth = 1;
        let mut child_start: Option<(usize, bool)> = None;
        while let Some(x) = tz.next_tok()? {
            match x.kind {
                TokKind::Start | TokKind::Empty => {
                    if depth == 1 {
                        let keep = !matches!(x.local(cell), b"v" | b"is");
                        if x.kind == TokKind::Empty {
                            if keep {
                                body.extend_from_slice(&cell[x.start..x.end]);
                            }
                            continue;
                        }
                        child_start = Some((x.start, keep));
                    }
                    if x.kind == TokKind::Start {
                        depth += 1;
                    }
                }
                TokKind::End => {
                    depth -= 1;
                    if depth == 1 {
                        if let Some((s0, keep)) = child_start.take() {
                            if keep {
                                body.extend_from_slice(&cell[s0..x.end]);
                            }
                        }
                    }
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = format!("<{q}{attrs}{tattr}>").into_bytes();
    out.extend(body);
    out.extend(vel.into_bytes());
    out.extend(format!("</{q}>").into_bytes());
    Ok(out)
}

fn needs_preserve(s: &str) -> bool {
    s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace) || s.contains('\n') || s.contains("  ")
}

/// Shortest round-trip representation, as Excel writes doubles.
pub(crate) fn fmt_number(n: f64) -> String {
    if n == n.trunc() && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let s = format!("{n}");
        if s.len() > 20 {
            format!("{n:e}").replace('e', "E")
        } else {
            s
        }
    }
}

fn scan_cell_body(
    tz: &mut Tokenizer<'_>,
    xml: &[u8],
    at: CellRef,
    arrays: &mut Vec<(CellRef, Range, bool)>,
    shared: &mut HashMap<u32, (CellRef, String)>,
) -> Result<FKind> {
    let mut fkind = FKind::None;
    let mut depth = 1;
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start | TokKind::Empty => {
                if t.local(xml) == b"f" {
                    fkind = classify_f(&t, xml, at, arrays);
                    let text = if t.kind == TokKind::Start { collect_text(tz, xml, &[])? } else { String::new() };
                    if let FKind::SharedChild(si) = fkind {
                        if !text.is_empty() {
                            fkind = FKind::SharedMaster(si);
                            shared.insert(si, (at, text));
                        }
                    }
                } else if t.kind == TokKind::Start {
                    tz.skip_to_end()?;
                }
            }
            TokKind::End => {
                depth -= 1;
                if depth == 0 {
                    return Ok(fkind);
                }
            }
            _ => {}
        }
    }
    Err(Error::Xml("unterminated <c>".into()))
}

fn classify_f(t: &Tok, xml: &[u8], at: CellRef, arrays: &mut Vec<(CellRef, Range, bool)>) -> FKind {
    match t.attr(xml, b"t") {
        Some(b"shared") => match t.attr(xml, b"si").and_then(parse_u32) {
            Some(si) => FKind::SharedChild(si),
            None => FKind::Normal,
        },
        Some(kind @ (b"array" | b"dataTable")) => {
            let r =
                t.attr(xml, b"ref").and_then(|v| Range::parse(&unescape(v))).unwrap_or(Range { first: at, last: at });
            arrays.push((at, r, kind == b"array"));
            FKind::Array
        }
        _ => FKind::Normal,
    }
}
