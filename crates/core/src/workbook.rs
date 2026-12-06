//! Workbook: sheet lookup, shared strings, and save orchestration.

use crate::cellref::{CellRef, Range};
use crate::error::{Error, Result};
use crate::package::Package;
use crate::rels::{self, parse_rels, rels_path_for, resolve_target};
use crate::sheet::{Cell, CellValue, Edit, SheetIndex};
use crate::structure::{self, PivotCacheDef, PivotSource, TableDef};
use crate::xml::{collect_text, decode_xstring, prefix_of, unescape, TokKind, Tokenizer};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetKind {
    Worksheet,
    Chartsheet,
    Dialogsheet,
    Other,
}

#[derive(Debug, Clone)]
pub struct SheetInfo {
    pub name: String,
    pub kind: SheetKind,
    /// "visible", "hidden" or "veryHidden"
    pub state: String,
    pub part: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SaveOptions {
    /// Ask Excel/LibreOffice to recalculate all formulas when the file is
    /// opened, so cached results of formulas depending on edited cells are not
    /// stale. Adds `fullCalcOnLoad="1"` to `<calcPr>` in workbook.xml.
    pub recalc_on_open: bool,
}

impl Default for SaveOptions {
    fn default() -> Self {
        SaveOptions { recalc_on_open: true }
    }
}

pub struct Workbook {
    pub(crate) pkg: Package,
    pub(crate) wb_part: String,
    pub(crate) sheets: Vec<SheetInfo>,
    pub(crate) sst_part: Option<String>,
    pub(crate) sst: Option<Vec<String>>,
    pub(crate) loaded: HashMap<usize, SheetIndex>,
    pub options: SaveOptions,
    /// Lazily parsed Excel tables (invalidated by structural changes).
    pub(crate) tables: Option<Vec<TableDef>>,
    /// Pending table column renames: (table part, column index) -> new name.
    pub(crate) renames: BTreeMap<(String, usize), String>,
    /// Cells edited since open, per sheet index (for pivot staleness).
    pub(crate) dirty: Vec<(usize, CellRef)>,
    pub(crate) any_edit: bool,
    pub(crate) formulas_touched: bool,
    /// Consistency actions taken on save (for reports).
    pub(crate) notes: Vec<String>,
    /// Number of `cellXfs` records (cached for style validation).
    pub(crate) xf_count: Option<u32>,
}

impl Workbook {
    /// Open an .xlsx / .xlsm / .xltx / .xltm package from bytes.
    pub fn open(bytes: Vec<u8>) -> Result<Self> {
        let mut pkg = Package::open(bytes)?;
        let root_rels = pkg.read("_rels/.rels")?.ok_or_else(|| Error::Package("missing _rels/.rels".into()))?;
        let wb_part = parse_rels(&root_rels)?
            .into_iter()
            .find(|r| r.rel_type.ends_with(rels::REL_OFFICE_DOCUMENT) && !r.external)
            .map(|r| resolve_target("", &r.target))
            .ok_or_else(|| Error::Package("no officeDocument relationship".into()))?;
        let wb_xml = pkg.read(&wb_part)?.ok_or_else(|| Error::Package(format!("missing {wb_part}")))?;
        let wb_rels = parse_rels(&pkg.read(&rels_path_for(&wb_part))?.unwrap_or_default())?;
        let rel_by_id: HashMap<&str, &rels::Relationship> = wb_rels.iter().map(|r| (r.id.as_str(), r)).collect();

        let mut sheets = vec![];
        let mut tz = Tokenizer::new(&wb_xml);
        while let Some(t) = tz.next_tok()? {
            if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&wb_xml) == b"sheet" {
                let mut name = String::new();
                let mut state = "visible".to_string();
                let mut rid = None;
                for (k, v) in t.attrs(&wb_xml) {
                    match k {
                        b"name" => name = unescape(v).into_owned(),
                        b"state" => state = unescape(v).into_owned(),
                        _ if crate::xml::local_name(k) == b"id" && !prefix_of(k).is_empty() => {
                            rid = Some(unescape(v).into_owned())
                        }
                        _ => {}
                    }
                }
                let rel = rid.as_deref().and_then(|id| rel_by_id.get(id));
                let kind = match rel.map(|r| r.rel_type.as_str()) {
                    Some(t) if t.ends_with(rels::REL_WORKSHEET) => SheetKind::Worksheet,
                    Some(t) if t.ends_with("/chartsheet") => SheetKind::Chartsheet,
                    Some(t) if t.ends_with("/dialogsheet") => SheetKind::Dialogsheet,
                    _ => SheetKind::Other,
                };
                let part = rel.filter(|r| !r.external).map(|r| resolve_target(&wb_part, &r.target));
                sheets.push(SheetInfo { name, kind, state, part });
            }
        }
        let sst_part = wb_rels
            .iter()
            .find(|r| r.rel_type.ends_with(rels::REL_SHARED_STRINGS) && !r.external)
            .map(|r| resolve_target(&wb_part, &r.target));
        Ok(Workbook {
            pkg,
            wb_part,
            sheets,
            sst_part,
            sst: None,
            loaded: HashMap::new(),
            options: SaveOptions::default(),
            tables: None,
            renames: BTreeMap::new(),
            dirty: vec![],
            any_edit: false,
            formulas_touched: false,
            notes: vec![],
            xf_count: None,
        })
    }

    pub fn sheets(&self) -> &[SheetInfo] {
        &self.sheets
    }

    pub fn sheet_names(&self) -> Vec<String> {
        self.sheets.iter().map(|s| s.name.clone()).collect()
    }

    /// All part names in the package (useful for diagnostics and tests).
    pub fn part_names(&self) -> Vec<String> {
        self.pkg.part_names()
    }

    pub(crate) fn sheet_idx(&self, name: &str) -> Result<usize> {
        self.sheets
            .iter()
            .position(|s| s.name == name)
            .or_else(|| self.sheets.iter().position(|s| s.name.eq_ignore_ascii_case(name)))
            .ok_or_else(|| Error::SheetNotFound(name.to_string()))
    }

    pub(crate) fn index(&mut self, name: &str) -> Result<&mut SheetIndex> {
        let i = self.sheet_idx(name)?;
        if !self.loaded.contains_key(&i) {
            let info = &self.sheets[i];
            if info.kind != SheetKind::Worksheet {
                return Err(Error::NotAWorksheet(name.to_string()));
            }
            let part = info.part.clone().ok_or_else(|| Error::Package(format!("sheet {name} has no part")))?;
            let xml = self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))?;
            self.loaded.insert(i, SheetIndex::build(xml)?);
        }
        Ok(self.loaded.get_mut(&i).unwrap())
    }

    fn load_sst(&mut self) -> Result<()> {
        if self.sst.is_some() {
            return Ok(());
        }
        let mut out = vec![];
        if let Some(p) = &self.sst_part {
            if let Some(xml) = self.pkg.read(p)? {
                let mut tz = Tokenizer::new(&xml);
                while let Some(t) = tz.next_tok()? {
                    if t.local(&xml) == b"si" {
                        match t.kind {
                            TokKind::Start => {
                                let s = collect_text(&mut tz, &xml, &[b"rPh"])?;
                                out.push(decode_xstring(&s).into_owned());
                            }
                            TokKind::Empty => out.push(String::new()),
                            _ => {}
                        }
                    }
                }
            }
        }
        self.sst = Some(out);
        Ok(())
    }

    /// Read one cell. `reference` is an A1 reference like `B2`.
    pub fn get_cell(&mut self, sheet: &str, reference: &str) -> Result<Cell> {
        let at = CellRef::parse(reference)?;
        self.load_sst()?;
        let sst = self.sst.take().unwrap();
        let r = self.index(sheet).and_then(|idx| idx.get(at, &|i| sst.get(i).cloned()));
        self.sst = Some(sst);
        r
    }

    /// All non-empty cells of a sheet in row-major order.
    pub fn cells(&mut self, sheet: &str) -> Result<Vec<(CellRef, Cell)>> {
        self.load_sst()?;
        let sst = self.sst.take().unwrap();
        let r = self.index(sheet).and_then(|idx| idx.cells(&|i| sst.get(i).cloned()));
        self.sst = Some(sst);
        r
    }

    /// Visit a sheet's rows in order (row number, non-empty cells by column), one row at a time;
    /// `f` returns false to stop. Pending edits are not applied.
    pub fn for_each_row(&mut self, sheet: &str, f: &mut dyn FnMut(u32, Vec<(u32, Cell)>) -> bool) -> Result<()> {
        self.load_sst()?;
        let sst = self.sst.take().unwrap();
        let r = self.index(sheet).and_then(|idx| idx.for_each_row(&|i| sst.get(i).cloned(), f));
        self.sst = Some(sst);
        r
    }

    /// Non-empty cells inside `range` (pending edits applied). Cheaper than
    /// [`Workbook::cells`] on large sheets: only the range's rows are read.
    pub fn cells_in(&mut self, sheet: &str, range: Range) -> Result<Vec<(CellRef, Cell)>> {
        self.load_sst()?;
        let sst = self.sst.take().unwrap();
        let r = self.index(sheet).and_then(|idx| idx.cells_in(range, &|i| sst.get(i).cloned()));
        self.sst = Some(sst);
        r
    }

    /// Style index of every cell inside `range`, empty cells included
    /// (cells without a style are omitted).
    pub fn styles_in(&mut self, sheet: &str, range: Range) -> Result<Vec<(CellRef, u32)>> {
        self.load_sst()?;
        let sst = self.sst.take().unwrap();
        let r = self.index(sheet).and_then(|idx| idx.styles_in(range, &|i| sst.get(i).cloned()));
        self.sst = Some(sst);
        r
    }

    /// Cheap per-sheet statistics from the index: `(row elements, formula cells)`.
    pub fn sheet_stats(&mut self, sheet: &str) -> Result<(usize, usize)> {
        Ok(self.index(sheet)?.stats())
    }

    /// Row numbers that have a `<row>` element, ascending (first `limit`).
    pub fn row_numbers(&mut self, sheet: &str, limit: usize) -> Result<Vec<u32>> {
        Ok(self.index(sheet)?.row_numbers().take(limit).collect())
    }

    /// Byte span `(cell, start, end)` of every `<c>` element in the sheet part
    /// as stored in the package (pending edits are not reflected).
    pub fn cell_spans(&mut self, sheet: &str) -> Result<Vec<(CellRef, usize, usize)>> {
        self.index(sheet)?.cell_spans()
    }

    /// Raw (decompressed) bytes of any package part, e.g. `xl/styles.xml`.
    pub fn read_part(&mut self, name: &str) -> Result<Option<Vec<u8>>> {
        self.pkg.read(name)
    }

    /// Name of the main workbook part (usually `xl/workbook.xml`).
    pub fn workbook_part(&self) -> &str {
        &self.wb_part
    }

    /// The sheet's declared used range (`<dimension>`), if any.
    pub fn dimension(&mut self, sheet: &str) -> Result<Option<Range>> {
        Ok(self.index(sheet)?.dimension())
    }

    fn edit(&mut self, sheet: &str, reference: &str, e: Edit) -> Result<()> {
        let at = CellRef::parse(reference)?;
        let si = self.sheet_idx(sheet)?;
        self.check_table_header(si, at, &e)?;
        let idx = self.index(sheet)?;
        idx.prepare_edit(at)?;
        idx.edits.insert(at, e);
        Ok(())
    }

    /// Set a cell's value, keeping its style. Replaces any formula.
    pub fn set_value(&mut self, sheet: &str, reference: &str, value: CellValue) -> Result<()> {
        self.edit(sheet, reference, Edit::Value(value))
    }

    /// Set a cell's formula (with or without a leading `=`), keeping its style.
    pub fn set_formula(&mut self, sheet: &str, reference: &str, formula: &str) -> Result<()> {
        let f = formula.trim_start();
        let f = f.strip_prefix('=').unwrap_or(f);
        self.edit(sheet, reference, Edit::Formula(crate::formula::to_file_formula(f)))
    }

    /// Set a cell's formula as a single-cell array formula (Excel's Ctrl+Shift+Enter), keeping its style.
    /// Use for array-style formulas (`TEXTJOIN(",",TRUE,IF(A1:A9=1,B1:B9,""))`): stored as a plain formula,
    /// Excel and LibreOffice would apply implicit intersection to its ranges instead.
    pub fn set_array_formula(&mut self, sheet: &str, reference: &str, formula: &str) -> Result<()> {
        let f = formula.trim_start();
        let f = f.strip_prefix('=').unwrap_or(f);
        self.edit(sheet, reference, Edit::ArrayFormula(crate::formula::to_file_formula(f)))
    }

    /// Array formulas stored in the sheet (`t="array"`, legacy or dynamic): master cell and range.
    pub fn array_formulas(&mut self, sheet: &str) -> Result<Vec<(CellRef, Range)>> {
        Ok(self.index(sheet)?.array_formulas())
    }

    /// Array formulas stored as Excel 365 dynamic arrays (the master cell carries `cm`): their range
    /// is a spill, which Excel resizes when the result changes size.
    pub fn dynamic_array_masters(&mut self, sheet: &str) -> Result<Vec<CellRef>> {
        let idx = self.index(sheet)?;
        Ok(idx.array_formulas().into_iter().map(|(at, _)| at).filter(|at| idx.has_cell_metadata(*at)).collect())
    }

    /// Store a computed result for a formula cell without touching its
    /// formula (the `<f>` element is kept byte for byte). Use after
    /// evaluating the workbook so readers that do not recalculate see
    /// current values. Inside an array formula's range any cell takes a
    /// value (the master keeps its `<f>`). Refused for cells without a formula
    /// and for data tables.
    pub fn set_cached_value(&mut self, sheet: &str, reference: &str, value: CellValue) -> Result<()> {
        let at = CellRef::parse(reference)?;
        self.index(sheet)?.set_cached(at, value)
    }

    /// Positions of formula cells on a sheet (pending formula edits included).
    pub fn formula_cells(&mut self, sheet: &str) -> Result<Vec<CellRef>> {
        Ok(self.index(sheet)?.formula_cells())
    }

    /// Clear a cell's value and formula, keeping its style.
    pub fn clear(&mut self, sheet: &str, reference: &str) -> Result<()> {
        self.edit(sheet, reference, Edit::Clear)
    }

    /// Render pending cell edits into the package and apply the consistency
    /// fixes they need (table column renames). Called by [`Workbook::save`] and
    /// before structural operations.
    pub(crate) fn flush(&mut self) -> Result<()> {
        let keys: Vec<usize> = self.loaded.keys().copied().collect();
        for i in keys {
            let idx = self.loaded.get(&i).unwrap();
            if idx.edits.is_empty() && idx.restyle.is_empty() {
                continue;
            }
            self.formulas_touched |= idx.touches_formulas();
            self.dirty.extend(idx.edits.keys().map(|at| (i, *at)));
            if let Some(xml) = idx.render()? {
                let part = self.sheets[i].part.clone().unwrap();
                self.pkg.write(&part, xml);
                // Drop the stale index; it is rebuilt lazily from the new XML
                // if the workbook is edited again after saving.
                self.loaded.remove(&i);
                self.any_edit = true;
            }
        }
        if !self.renames.is_empty() {
            self.apply_renames()?;
        }
        Ok(())
    }

    /// Serialize the workbook. Only edited worksheets are rewritten (and only
    /// the edited cells within them); every other part is copied verbatim.
    pub fn save(&mut self) -> Result<Vec<u8>> {
        self.flush()?;
        if self.any_edit {
            self.flag_stale_pivots()?;
        }
        if self.formulas_touched {
            self.drop_calc_chain()?;
        }
        if self.any_edit && self.options.recalc_on_open {
            self.set_full_calc_on_load()?;
        }
        self.pkg.save()
    }

    /// Consistency actions taken so far (table column renames propagated,
    /// pivots flagged to refresh, …), for reports. Cleared by this call.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// Excel tables in the workbook.
    pub fn tables(&mut self) -> Result<Vec<TableDef>> {
        if self.tables.is_none() {
            let mut out = vec![];
            for (i, s) in self.sheets.clone().iter().enumerate() {
                let Some(part) = &s.part else { continue };
                let rx = self.pkg.read(&structure::rels_of(part))?;
                for tp in structure::rels_targets(rx, part, "/table") {
                    if let Some(x) = self.pkg.read(&tp)? {
                        if let Some(t) = structure::parse_table(&x, &tp, i) {
                            out.push(t);
                        }
                    }
                }
            }
            self.tables = Some(out);
        }
        Ok(self.tables.clone().unwrap())
    }

    /// Pivot caches declared in workbook.xml.
    pub fn pivot_caches(&mut self) -> Result<Vec<PivotCacheDef>> {
        let rx = self.pkg.read(&structure::rels_of(&self.wb_part))?;
        let mut out = vec![];
        for p in structure::rels_targets(rx, &self.wb_part, "/pivotCacheDefinition") {
            if let Some(x) = self.pkg.read(&p)? {
                out.push(structure::parse_pivot_cache(&x, &p));
            }
        }
        Ok(out)
    }

    /// Resolve a pivot source to (sheet index, range).
    pub fn pivot_source_range(&mut self, src: &PivotSource) -> Result<Option<(usize, Range)>> {
        Ok(match src {
            PivotSource::Range { sheet, range } => self.sheet_idx(sheet).ok().map(|i| (i, *range)),
            PivotSource::Name(n) => {
                if let Some(t) = self
                    .tables()?
                    .into_iter()
                    .find(|t| t.name.eq_ignore_ascii_case(n) || t.display_name.eq_ignore_ascii_case(n))
                {
                    Some((t.sheet, t.range))
                } else {
                    self.defined_name_area(n)?
                }
            }
            PivotSource::Other => None,
        })
    }

    /// A workbook-scoped defined name that is a single sheet-qualified area.
    fn defined_name_area(&mut self, name: &str) -> Result<Option<(usize, Range)>> {
        let xml = self.pkg.read(&self.wb_part.clone())?.unwrap_or_default();
        let mut tz = Tokenizer::new(&xml);
        while let Some(t) = tz.next_tok()? {
            if t.kind == TokKind::Start && t.local(&xml) == b"definedName" {
                let n = t.attr(&xml, b"name").map(|v| unescape(v).into_owned()).unwrap_or_default();
                let text = collect_text(&mut tz, &xml, &[])?;
                if n.eq_ignore_ascii_case(name) {
                    let refs = crate::refs::refs(&text);
                    if let [r] = refs.as_slice() {
                        if let Some(s) = &r.sheet {
                            if let Ok(i) = self.sheet_idx(s) {
                                let a = r.area;
                                return Ok(Some((
                                    i,
                                    Range {
                                        first: CellRef { row: a.r1, col: a.c1 },
                                        last: CellRef { row: a.r2, col: a.c2 },
                                    },
                                )));
                            }
                        }
                    }
                }
            }
        }
        Ok(None)
    }

    /// Writing a table's header cell renames the column, as in Excel. Only a
    /// non-empty, unique text value is accepted.
    fn check_table_header(&mut self, si: usize, at: CellRef, e: &Edit) -> Result<()> {
        if matches!(e, Edit::Raw(_)) {
            return Ok(());
        }
        let tables = self.tables()?;
        for t in tables.iter().filter(|t| t.sheet == si && t.header_row() == Some(at.row) && t.range.contains(at)) {
            let ci = (at.col - t.range.first.col) as usize;
            let old = t.columns.get(ci).cloned().unwrap_or_default();
            let here = format!("{}!{}", self.sheets[si].name, at.to_a1());
            match e {
                Edit::Value(CellValue::String(s)) if !s.trim().is_empty() => {
                    if let Some(other) = t.columns.iter().enumerate().find(|(j, c)| *j != ci && c.eq_ignore_ascii_case(s)) {
                        return Err(Error::TableHeader(format!(
                            "{here} is the header of column {old:?} in table {}; the table already has a column named {:?} (headers must be unique)",
                            t.display_name, other.1
                        )));
                    }
                    let key = (t.part.clone(), ci);
                    if *s == old {
                        self.renames.remove(&key);
                    } else {
                        self.renames.insert(key, s.clone());
                    }
                }
                _ => {
                    return Err(Error::TableHeader(format!(
                        "{here} is the header of column {old:?} in table {}. A table header must be non-empty text: write a text value to rename the column (structured references, the table definition and pivot fields follow), or edit the data rows below it",
                        t.display_name
                    )))
                }
            }
        }
        Ok(())
    }

    /// Propagate table column renames: table part, structured references in
    /// every formula, defined names and pivot cache fields.
    fn apply_renames(&mut self) -> Result<()> {
        let renames = std::mem::take(&mut self.renames);
        let tables = self.tables()?;
        for ((tpart, ci), new) in renames {
            let Some(t) = tables.iter().find(|t| t.part == tpart).cloned() else { continue };
            let xml = self.pkg.read(&tpart)?.ok_or_else(|| Error::Package(format!("missing {tpart}")))?;
            let (mut txml, old) = structure::rename_table_column_part(&xml, ci, &new)?;
            if old == new {
                continue;
            }
            let tname = t.display_name.clone();
            let mut n_formulas = 0usize;
            // Column formulas in every table part (calculatedColumnFormula, totalsRowFormula).
            for ot in &tables {
                let base = if ot.part == tpart { txml.clone() } else { self.pkg.read(&ot.part)?.unwrap_or_default() };
                let in_t = ot.part == tpart;
                if let Some(nx) =
                    structure::rewrite_texts(&base, &[b"calculatedColumnFormula", b"totalsRowFormula"], |_, f| {
                        crate::refs::rename_struct_column(f, &tname, &old, &new, in_t)
                    })?
                {
                    if ot.part == tpart {
                        txml = nx;
                    } else {
                        self.pkg.write(&ot.part, nx);
                    }
                }
            }
            self.pkg.write(&tpart, txml);
            // Cell formulas on every worksheet.
            for (si, s) in self.sheets.clone().iter().enumerate() {
                if s.kind != SheetKind::Worksheet {
                    continue;
                }
                let Some(part) = &s.part else { continue };
                let Some(x) = self.pkg.read(part)? else { continue };
                if si != t.sheet
                    && memchr::memmem::find(&x.to_ascii_lowercase(), tname.to_ascii_lowercase().as_bytes()).is_none()
                {
                    continue;
                }
                let range = t.range;
                let same = si == t.sheet;
                if let Some(nx) = structure::rewrite_texts(&x, &[b"f"], |c, f| {
                    let in_t = same && c.cell.is_some_and(|at| range.contains(at));
                    let r = crate::refs::rename_struct_column(f, &tname, &old, &new, in_t);
                    if r.is_some() {
                        n_formulas += 1;
                    }
                    r
                })? {
                    self.pkg.write(part, nx);
                    self.loaded.remove(&si);
                }
            }
            // Defined names.
            let wbx = self.pkg.read(&self.wb_part.clone())?.unwrap_or_default();
            if let Some(nx) = structure::rewrite_texts(&wbx, &[b"definedName"], |_, f| {
                let r = crate::refs::rename_struct_column(f, &tname, &old, &new, false);
                if r.is_some() {
                    n_formulas += 1;
                }
                r
            })? {
                self.pkg.write(&self.wb_part.clone(), nx);
            }
            // Pivot caches reading from this table keep finding the field.
            let mut pivots = 0;
            for pc in self.pivot_caches()? {
                if let PivotSource::Name(n) = &pc.source {
                    if n.eq_ignore_ascii_case(&t.name) || n.eq_ignore_ascii_case(&t.display_name) {
                        let x = self.pkg.read(&pc.part)?.unwrap_or_default();
                        if let Some(nx) = structure::rename_cache_field(&x, &old, &new)? {
                            self.pkg.write(&pc.part, nx);
                            pivots += 1;
                        }
                    }
                }
            }
            let mut note = format!("table {tname}: column {old:?} renamed to {new:?} to match its header cell");
            if n_formulas > 0 {
                note.push_str(&format!("; {n_formulas} formula(s) using {tname}[{old}] updated"));
            }
            if pivots > 0 {
                note.push_str(&format!("; {pivots} pivot cache field(s) renamed so pivots keep the field on refresh"));
            }
            self.notes.push(note);
        }
        self.tables = None;
        Ok(())
    }

    /// Pivot caches whose source range contains edited cells get
    /// `refreshOnLoad="1"`, so Excel rebuilds them when the file is opened.
    fn flag_stale_pivots(&mut self) -> Result<()> {
        if self.dirty.is_empty() {
            return Ok(());
        }
        for pc in self.pivot_caches()? {
            let Some((si, range)) = self.pivot_source_range(&pc.source)? else { continue };
            let hits = self.dirty.iter().filter(|(s, at)| *s == si && range.contains(*at)).count();
            if hits == 0 || pc.refresh_on_load {
                continue;
            }
            let x = self.pkg.read(&pc.part)?.unwrap_or_default();
            if let Some(nx) = structure::set_root_attr(&x, b"pivotCacheDefinition", "refreshOnLoad", "1")? {
                self.pkg.write(&pc.part, nx);
                self.notes.push(format!(
                    "pivot cache {} reads {}!{} where {hits} cell(s) changed: set refreshOnLoad so pivots refresh when the file is opened",
                    pc.part,
                    self.sheets[si].name,
                    range.to_a1()
                ));
            }
        }
        Ok(())
    }

    /// Remove xl/calcChain.xml (Excel rebuilds it). A stale calc chain that
    /// lists cells which no longer hold formulas makes Excel repair the file.
    fn drop_calc_chain(&mut self) -> Result<()> {
        let rels_path = rels_path_for(&self.wb_part);
        let rels_xml = match self.pkg.read(&rels_path)? {
            Some(x) => x,
            None => return Ok(()),
        };
        let rs = parse_rels(&rels_xml)?;
        let cc: Vec<&rels::Relationship> = rs.iter().filter(|r| r.rel_type.ends_with(rels::REL_CALC_CHAIN)).collect();
        if cc.is_empty() {
            return Ok(());
        }
        let spans: Vec<(usize, usize)> = cc.iter().map(|r| r.span).collect();
        for r in &cc {
            let part = resolve_target(&self.wb_part, &r.target);
            self.pkg.remove(&part);
            if let Some(ct) = self.pkg.read("[Content_Types].xml")? {
                if let Some(sp) = rels::find_override(&ct, &part)? {
                    self.pkg.write("[Content_Types].xml", rels::remove_spans(&ct, &[sp]));
                }
            }
        }
        self.pkg.write(&rels_path, rels::remove_spans(&rels_xml, &spans));
        Ok(())
    }

    fn set_full_calc_on_load(&mut self) -> Result<()> {
        let xml = match self.pkg.read(&self.wb_part)? {
            Some(x) => x,
            None => return Ok(()),
        };
        let mut tz = Tokenizer::new(&xml);
        let mut prefix: Vec<u8> = vec![];
        let mut insert_after: Option<usize> = None;
        let mut depth = 0;
        while let Some(t) = tz.next_tok()? {
            match t.kind {
                TokKind::Start | TokKind::Empty => {
                    let local = t.local(&xml);
                    if depth == 0 && local == b"workbook" {
                        prefix = prefix_of(t.qname(&xml)).to_vec();
                    }
                    if depth == 1 && local == b"calcPr" {
                        // Patch the existing element.
                        let new = match t.attr(&xml, b"fullCalcOnLoad") {
                            Some(v) if v == b"1" || v == b"true" => return Ok(()),
                            Some(v) => {
                                let o = v.as_ptr() as usize - xml.as_ptr() as usize;
                                splice(&xml, o, o + v.len(), b"1")
                            }
                            None => splice(&xml, t.attrs.1, t.attrs.1, b" fullCalcOnLoad=\"1\""),
                        };
                        self.pkg.write(&self.wb_part.clone(), new);
                        return Ok(());
                    }
                    if depth == 1
                        && matches!(local, b"sheets" | b"functionGroups" | b"externalReferences" | b"definedNames")
                    {
                        if t.kind == TokKind::Empty {
                            insert_after = Some(t.end);
                        } else {
                            tz.skip_to_end()?;
                            insert_after = Some(tz.position());
                        }
                        continue;
                    }
                    if t.kind == TokKind::Start {
                        depth += 1;
                    }
                }
                TokKind::End => depth -= 1,
                _ => {}
            }
        }
        if let Some(pos) = insert_after {
            let p = String::from_utf8_lossy(&prefix);
            let el = format!("<{p}calcPr fullCalcOnLoad=\"1\"/>");
            let new = splice(&xml, pos, pos, el.as_bytes());
            self.pkg.write(&self.wb_part.clone(), new);
        }
        Ok(())
    }
}

fn splice(xml: &[u8], s: usize, e: usize, rep: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(xml.len() + rep.len());
    v.extend_from_slice(&xml[..s]);
    v.extend_from_slice(rep);
    v.extend_from_slice(&xml[e..]);
    v
}
