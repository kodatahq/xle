//! Creating Excel tables (Insert > Table). New parts: the table. Existing parts change only
//! where the table is registered: the sheet's `<tableParts>`, its rels and
//! `[Content_Types].xml`. Header cells must already hold the column names; cell values are
//! not changed here (a totals row's cells are written by the caller).

use crate::cellref::{CellRef, Range};
use crate::charts::ensure_r_namespace;
use crate::error::{Error, Result};
use crate::layout::{merged_ranges, root_children, set_child};
use crate::rels::rels_path_for;
use crate::sheet::CellValue;
use crate::sheets::{add_relationship, ensure_content_type, relative_path};
use crate::structure::splice;
use crate::workbook::{SheetKind, Workbook};
use crate::xml::{escape, TokKind, Tokenizer};

const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL_TABLE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/table";
const CT_TABLE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml";

/// What a totals-row cell of a new table holds.
#[derive(Debug, Clone, PartialEq)]
pub enum TotalsCell {
    None,
    Label(String),
    /// `totalsRowFunction` (sum, average, count, countNums, max, min, stdDev, var).
    Function(String),
}

/// A table to add. `range` includes the header row and, with totals, the totals row.
#[derive(Debug, Clone)]
pub struct NewTable {
    pub name: String,
    pub range: Range,
    pub style: String,
    pub totals: Option<Vec<TotalsCell>>,
}

/// `SUBTOTAL` code for a totals-row function, as Excel writes it.
pub fn subtotal_code(f: &str) -> Option<u32> {
    Some(match f {
        "average" => 101,
        "count" => 103,
        "countNums" => 102,
        "max" => 104,
        "min" => 105,
        "stdDev" => 107,
        "sum" => 109,
        "var" => 110,
        _ => return None,
    })
}

/// A column name inside a structured reference: `'`, `[`, `]` and `#` are escaped with `'`.
pub fn escape_column(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if matches!(c, '\'' | '[' | ']' | '#') {
            s.push('\'');
        }
        s.push(c);
    }
    s
}

impl Workbook {
    /// Header texts of `range`'s first row, refused unless every cell holds a unique,
    /// non-empty name (numbers are taken as their text, as Excel does).
    pub fn table_headers(&mut self, sheet: &str, range: Range) -> Result<Vec<String>> {
        let mut names: Vec<String> = vec![];
        for col in range.first.col..=range.last.col {
            let at = CellRef { row: range.first.row, col };
            let c = self.get_cell(sheet, &at.to_a1())?;
            if c.formula.is_some() {
                return Err(Error::Refused(format!(
                    "{}: a table header cannot be a formula; type the column name",
                    at.to_a1()
                )));
            }
            let n = match &c.value {
                CellValue::String(s) => s.trim().to_string(),
                CellValue::Number(n) => {
                    if n.fract() == 0.0 && n.abs() < 1e15 {
                        format!("{}", *n as i64)
                    } else {
                        n.to_string()
                    }
                }
                CellValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
                _ => String::new(),
            };
            if n.is_empty() {
                return Err(Error::Refused(format!(
                    "{}: the first row of a table holds its column names, and this cell is empty; write a name first",
                    at.to_a1()
                )));
            }
            if names.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
                return Err(Error::Refused(format!(
                    "{}: column name {n:?} appears twice; table column names must be unique",
                    at.to_a1()
                )));
            }
            names.push(n);
        }
        Ok(names)
    }

    /// Add a table to `sheet`. Returns the new table part.
    pub fn add_table(&mut self, sheet: &str, t: &NewTable) -> Result<String> {
        crate::create::check_defined_name(&t.name).map_err(|_| {
            Error::Refused(format!(
                "invalid table name {:?}: start with a letter or _, then letters, digits, _ or . (no spaces), and not a cell reference",
                t.name
            ))
        })?;
        self.flush()?;
        let si = self.sheet_idx(sheet)?;
        if self.sheets[si].kind != SheetKind::Worksheet {
            return Err(Error::NotAWorksheet(sheet.to_string()));
        }
        let r = t.range;
        let min_rows = if t.totals.is_some() { 3 } else { 2 };
        if r.last.row - r.first.row + 1 < min_rows {
            return Err(Error::Refused(format!(
                "{}: a table needs a header row and at least one data row{}",
                r.to_a1(),
                if t.totals.is_some() { ", plus its totals row" } else { "" }
            )));
        }
        // Unique among tables and defined names, case-insensitively.
        let tables = self.tables()?;
        if tables.iter().any(|x| x.name.eq_ignore_ascii_case(&t.name) || x.display_name.eq_ignore_ascii_case(&t.name)) {
            return Err(Error::Refused(format!("a table named {:?} already exists", t.name)));
        }
        if self.defined_names_raw()?.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(&t.name)) {
            return Err(Error::Refused(format!(
                "{:?} is already a defined name; tables and names share one list",
                t.name
            )));
        }
        let overlaps = |a: &Range, b: &Range| {
            a.first.row <= b.last.row
                && b.first.row <= a.last.row
                && a.first.col <= b.last.col
                && b.first.col <= a.last.col
        };
        if let Some(x) = tables.iter().find(|x| x.sheet == si && overlaps(&x.range, &r)) {
            return Err(Error::Refused(format!(
                "{} overlaps table {} ({})",
                r.to_a1(),
                x.display_name,
                x.range.to_a1()
            )));
        }
        let part = self.sheets[si].part.clone().ok_or_else(|| Error::Package(format!("sheet {sheet} has no part")))?;
        let sx = self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))?;
        if let Some(m) = merged_ranges(&sx).into_iter().find(|m| overlaps(m, &r)) {
            return Err(Error::Refused(format!(
                "{} contains merged cells ({}); tables cannot hold merged cells: unmerge first",
                r.to_a1(),
                m.to_a1()
            )));
        }
        let (_, kids, _) = root_children(&sx)?;
        if let Some(k) = kids.iter().find(|k| k.local == b"autoFilter") {
            let mut tz = Tokenizer::new(&sx[k.start..k.end]);
            if let Some(tok) = tz.next_tok()? {
                let el = &sx[k.start..k.end];
                if let Some(af) =
                    tok.attr(el, b"ref").and_then(|v| Range::parse(&String::from_utf8_lossy(v).replace('$', "")))
                {
                    if overlaps(&af, &r) {
                        return Err(Error::Refused(format!(
                            "the sheet has an AutoFilter on {}; a table brings its own filter. Remove the sheet filter first",
                            af.to_a1()
                        )));
                    }
                }
            }
        }
        let headers = self.table_headers(sheet, r)?;
        let id = tables.iter().map(|x| x.id).max().unwrap_or(0) + 1;
        let tpart = self.free_part("xl/tables", "table", "xml");
        let data_last = if t.totals.is_some() { r.last.row - 1 } else { r.last.row };
        let af = Range { first: r.first, last: CellRef { row: data_last, col: r.last.col } };
        let mut cols = String::new();
        for (i, h) in headers.iter().enumerate() {
            let extra = match t.totals.as_ref().and_then(|v| v.get(i)) {
                Some(TotalsCell::Label(l)) => format!(" totalsRowLabel=\"{}\"", escape(l)),
                Some(TotalsCell::Function(f)) => format!(" totalsRowFunction=\"{}\"", escape(f)),
                _ => String::new(),
            };
            cols.push_str(&format!("<tableColumn id=\"{}\" name=\"{}\"{extra}/>", i + 1, escape(&encode_xstring(h))));
        }
        let totals_attr = if t.totals.is_some() { " totalsRowCount=\"1\"" } else { " totalsRowShown=\"0\"" };
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<table xmlns=\"{NS_MAIN}\" id=\"{id}\" name=\"{n}\" displayName=\"{n}\" ref=\"{}\"{totals_attr}><autoFilter ref=\"{}\"/><tableColumns count=\"{}\">{cols}</tableColumns><tableStyleInfo name=\"{}\" showFirstColumn=\"0\" showLastColumn=\"0\" showRowStripes=\"1\" showColumnStripes=\"0\"/></table>",
            r.to_a1(),
            af.to_a1(),
            headers.len(),
            escape(&t.style),
            n = escape(&t.name),
        );
        self.pkg.write(&tpart, xml.into_bytes());
        let mut ct = self.pkg.read("[Content_Types].xml")?.unwrap_or_default();
        if let Some(n) = ensure_content_type(&ct, &tpart, CT_TABLE)? {
            ct = n;
        }
        self.pkg.write("[Content_Types].xml", ct);
        let rels_path = rels_path_for(&part);
        let (nr, rid) = add_relationship(self.pkg.read(&rels_path)?, REL_TABLE, &relative_path(&part, &tpart), false)?;
        self.pkg.write(&rels_path, nr);
        let (sx, rp) = ensure_r_namespace(&sx)?;
        let (pfx, kids, _) = root_children(&sx)?;
        let nx = match kids.iter().find(|k| k.local == b"tableParts") {
            Some(k) => {
                // Append a <tablePart> and bump count.
                let el = &sx[k.start..k.end];
                let mut n = 0usize;
                let mut tz = Tokenizer::new(el);
                while let Some(tok) = tz.next_tok()? {
                    if matches!(tok.kind, TokKind::Start | TokKind::Empty) && tok.local(el) == b"tablePart" {
                        n += 1;
                    }
                }
                let new = format!("<{pfx}tableParts count=\"{}\">", n + 1);
                let inner_start = memchr::memchr(b'>', el).map(|p| p + 1).unwrap_or(el.len());
                let self_closing = el.ends_with(b"/>") && inner_start == el.len();
                let inner = if self_closing {
                    &b""[..]
                } else {
                    &el[inner_start..el.len() - format!("</{pfx}tableParts>").len()]
                };
                let full = format!(
                    "{new}{}<{pfx}tablePart {rp}:id=\"{rid}\"/></{pfx}tableParts>",
                    String::from_utf8_lossy(inner)
                );
                splice(&sx, k.start, k.end, full.as_bytes())
            }
            None => {
                let el = format!("<{pfx}tableParts count=\"1\"><{pfx}tablePart {rp}:id=\"{rid}\"/></{pfx}tableParts>");
                set_child(&sx, b"tableParts", Some(el.as_bytes()))?.unwrap_or(sx)
            }
        };
        self.pkg.write(&part, nx);
        self.loaded.remove(&si);
        self.tables = None;
        Ok(tpart)
    }
}

/// `_x000D_`-style escaping for characters XML cannot hold (control characters).
fn encode_xstring(s: &str) -> String {
    s.chars()
        .map(|c| if (c as u32) < 0x20 && c != '\t' { format!("_x{:04X}_", c as u32) } else { c.to_string() })
        .collect()
}

/// A column added to an existing table by [`Workbook::grow_table`].
#[derive(Debug, Clone)]
pub struct GrownColumn {
    pub name: String,
    pub totals: TotalsCell,
    /// A custom totals-row formula (without `=`), written as `totalsRowFunction="custom"`.
    pub totals_formula: Option<String>,
}

impl Workbook {
    /// Grow table `name` to `range` (same top-left corner, one or more columns to the right
    /// and/or rows below), as Excel's table auto-expansion does. `columns` names the added
    /// columns, left to right. Updates the table's `ref`, its autoFilter and `<tableColumns>`;
    /// cell values are not changed here (the caller writes header cells first).
    pub fn grow_table(&mut self, name: &str, range: Range, columns: &[GrownColumn]) -> Result<()> {
        let t = self
            .tables()?
            .into_iter()
            .find(|t| t.name.eq_ignore_ascii_case(name) || t.display_name.eq_ignore_ascii_case(name))
            .ok_or_else(|| Error::Refused(format!("no table named {name:?}")))?;
        let old = t.range;
        if range.first != old.first || range.last.row < old.last.row || range.last.col < old.last.col {
            return Err(Error::Refused(format!("{}: a table can only grow right or down", range.to_a1())));
        }
        if (range.last.col - old.last.col) as usize != columns.len() {
            return Err(Error::Refused("one name per added column is needed".into()));
        }
        let x = self.pkg.read(&t.part)?.ok_or_else(|| Error::Package(format!("missing {}", t.part)))?;
        let data_last = range.last.row - t.totals_rows;
        let af =
            Range { first: range.first, last: CellRef { row: data_last.max(range.first.row), col: range.last.col } };
        let mut sp: Vec<(usize, usize, Vec<u8>)> = vec![];
        let mut tz = Tokenizer::new(&x);
        let mut max_id = 0u32;
        let mut ncols = 0usize;
        let mut cols_end: Option<(usize, usize, bool)> = None; // (start of </tableColumns> or of the empty tag, end, empty)
        let mut cols_count: Option<(usize, usize)> = None;
        let mut pfx = String::new();
        let mut depth_table = false;
        while let Some(tok) = tz.next_tok()? {
            let l = tok.local(&x);
            match tok.kind {
                TokKind::Start | TokKind::Empty => match l {
                    b"table" if !depth_table => {
                        depth_table = true;
                        let q = tok.qname(&x);
                        pfx = String::from_utf8_lossy(crate::xml::prefix_of(q)).into_owned();
                        if let Some(v) = tok.attr(&x, b"ref") {
                            let o = crate::structure::offset_in(&x, v);
                            sp.push((o, o + v.len(), range.to_a1().into_bytes()));
                        }
                    }
                    b"autoFilter" => {
                        if let Some(v) = tok.attr(&x, b"ref") {
                            let o = crate::structure::offset_in(&x, v);
                            sp.push((o, o + v.len(), af.to_a1().into_bytes()));
                        }
                    }
                    b"tableColumns" => {
                        if let Some(v) = tok.attr(&x, b"count") {
                            let o = crate::structure::offset_in(&x, v);
                            cols_count = Some((o, o + v.len()));
                        }
                        if tok.kind == TokKind::Empty {
                            cols_end = Some((tok.start, tok.end, true));
                        }
                    }
                    b"tableColumn" => {
                        ncols += 1;
                        if let Some(id) =
                            tok.attr(&x, b"id").and_then(|v| std::str::from_utf8(v).ok()?.parse::<u32>().ok())
                        {
                            max_id = max_id.max(id);
                        }
                    }
                    _ => {}
                },
                TokKind::End if l == b"tableColumns" => cols_end = Some((tok.start, tok.end, false)),
                _ => {}
            }
        }
        let p = if pfx.is_empty() { String::new() } else { format!("{pfx}:") };
        let mut add = String::new();
        for (i, c) in columns.iter().enumerate() {
            let mut extra = match &c.totals {
                TotalsCell::Label(l) => format!(" totalsRowLabel=\"{}\"", escape(l)),
                TotalsCell::Function(f) => format!(" totalsRowFunction=\"{}\"", escape(f)),
                TotalsCell::None => String::new(),
            };
            let body = match &c.totals_formula {
                Some(f) => {
                    extra = " totalsRowFunction=\"custom\"".into();
                    format!(
                        "><{p}totalsRowFormula>{}</{p}totalsRowFormula></{p}tableColumn>",
                        crate::xml::escape_text(f)
                    )
                }
                None => "/>".into(),
            };
            add.push_str(&format!(
                "<{p}tableColumn id=\"{}\" name=\"{}\"{extra}{body}",
                max_id + 1 + i as u32,
                escape(&encode_xstring(&c.name))
            ));
        }
        if !columns.is_empty() {
            let (s, e, empty) = cols_end.ok_or_else(|| Error::Xml(format!("{}: no <tableColumns>", t.part)))?;
            if empty {
                sp.push((
                    s,
                    e,
                    format!("<{p}tableColumns count=\"{}\">{add}</{p}tableColumns>", columns.len()).into_bytes(),
                ));
            } else {
                sp.push((s, s, add.into_bytes()));
                if let Some((a, b)) = cols_count {
                    sp.push((a, b, (ncols + columns.len()).to_string().into_bytes()));
                }
            }
        }
        let nx = crate::structure::apply_splices(&x, sp);
        self.pkg.write(&t.part, nx);
        self.tables = None;
        Ok(())
    }
}
