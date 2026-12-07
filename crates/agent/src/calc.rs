//! Formula evaluation with a trust gate.
//!
//! The evaluator is IronCalc (MIT/Apache-2.0), chosen over Formualizer on the
//! GRID compatibility benchmark and on agreement with Excel's own cached values
//! in our corpus (see docs/agent-eval.md). It only ever *computes*: the file is
//! written by our surgical writer, which stores results as cached `<v>` values
//! and leaves every formula byte as it was.
//!
//! A value is reported only when it can be trusted:
//! - the engine first recalculates the file as it was opened and compares each
//!   formula cell with the value Excel saved; cells where it disagrees are not
//!   trusted;
//! - formulas using a function the engine does not implement are not trusted;
//! - anything that depends (through references, defined names, tables, or
//!   INDIRECT/OFFSET) on an untrusted cell is not trusted either;
//! - array-style formulas (a range used in arithmetic or a comparison, as in
//!   `LOOKUP(2,1/(A:A=x),B:B)` or `SUM((A1:A9="a")*B1:B9)`, or an array
//!   constant) are trusted only inside SUMPRODUCT. Elsewhere the evaluator's
//!   array semantics differ from Excel's (implicit intersection in normal
//!   formulas, LOOKUP over error values): a new one is refused, and one that
//!   reproduced Excel's saved value is kept only while none of its inputs
//!   changed.
//!
//! Untrusted cells are reported as `refused` with the reason, never with a value.

use crate::meta::Meta;
use crate::util::{err, quote_sheet, value_json, E, R};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use xle_core::refs::{self, Tok};
use xle_core::{CellRef, CellValue, Range, SheetKind, Workbook};

const VOLATILE: &[&str] = &["NOW", "TODAY", "RAND", "RANDBETWEEN", "RANDARRAY"];
const DYNAMIC: &[&str] = &["INDIRECT", "OFFSET", "INDEX", "CHOOSE"];

/// Seconds allowed for one evaluation (env `XLE_CALC_TIMEOUT`).
fn timeout() -> std::time::Duration {
    let s = std::env::var("XLE_CALC_TIMEOUT").ok().and_then(|v| v.parse().ok()).unwrap_or(60u64);
    std::time::Duration::from_secs(s)
}

pub(crate) type Key = (String, u32, u32);

/// Monotonic clock. `std::time::Instant` panics on wasm32-unknown-unknown;
/// `web-time` maps to the JS clock there and is `std::time::Instant` elsewhere.
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
enum Isolated {
    Failed(String),
    TimedOut,
}

/// Run one evaluation away from the caller: on its own thread with a large
/// stack, stdout silenced, panics caught and a wall-clock limit. On wasm32
/// there are no threads, so it runs inline (the host's CPU limit is the
/// timeout, and a panic traps the instance, which the host recreates).
#[cfg(not(target_arch = "wasm32"))]
fn isolated<T: Send + 'static>(
    name: &str,
    limit: std::time::Duration,
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, Isolated> {
    let (tx, rx) = std::sync::mpsc::channel();
    let quiet = QuietStdout::new();
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            let _ = tx.send(match r {
                Ok(x) => x,
                Err(_) => Err("the evaluator crashed on this workbook".to_string()),
            });
        })
        .map_err(|e| Isolated::Failed(format!("cannot start the evaluator: {e}")))?;
    let r = rx.recv_timeout(limit);
    drop(quiet);
    match r {
        Ok(x) => x.map_err(Isolated::Failed),
        Err(_) => Err(Isolated::TimedOut),
    }
}

#[cfg(target_arch = "wasm32")]
fn isolated<T>(_name: &str, _limit: std::time::Duration, f: impl FnOnce() -> Result<T, String>) -> Result<T, Isolated> {
    f().map_err(Isolated::Failed)
}

/// The evaluator prints diagnostics to stdout, which would corrupt JSON
/// output and the MCP stdio protocol. Point fd 1 at /dev/null while any
/// evaluation runs (reference-counted, so concurrent evaluations restore the
/// real stdout only when the last one ends).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct QuietStdout;

#[cfg(unix)]
static QUIET: std::sync::Mutex<(usize, i32)> = std::sync::Mutex::new((0, -1));

/// Windows: Rust's stdout writes to the process's standard output handle, so
/// point that handle at NUL. (count, saved handle, NUL handle) as integers.
#[cfg(windows)]
static QUIET_WIN: std::sync::Mutex<(usize, isize, isize)> = std::sync::Mutex::new((0, 0, 0));

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
impl QuietStdout {
    fn new() -> Self {
        #[cfg(unix)]
        {
            let mut g = QUIET.lock().unwrap_or_else(|e| e.into_inner());
            if g.0 == 0 {
                unsafe {
                    use std::io::Write;
                    let _ = std::io::stdout().flush();
                    let saved = libc::dup(1);
                    let null = libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY);
                    if saved >= 0 && null >= 0 {
                        libc::dup2(null, 1);
                    }
                    if null >= 0 {
                        libc::close(null);
                    }
                    g.1 = saved;
                }
            }
            g.0 += 1;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE};
            use windows_sys::Win32::Storage::FileSystem::{
                CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
            };
            use windows_sys::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_OUTPUT_HANDLE};
            let mut g = QUIET_WIN.lock().unwrap_or_else(|e| e.into_inner());
            if g.0 == 0 {
                unsafe {
                    use std::io::Write;
                    let _ = std::io::stdout().flush();
                    let name: Vec<u16> = "NUL\0".encode_utf16().collect();
                    let nul = CreateFileW(
                        name.as_ptr(),
                        GENERIC_WRITE,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        std::ptr::null(),
                        OPEN_EXISTING,
                        0,
                        std::ptr::null_mut(),
                    );
                    let saved = GetStdHandle(STD_OUTPUT_HANDLE);
                    if nul != INVALID_HANDLE_VALUE && !nul.is_null() {
                        SetStdHandle(STD_OUTPUT_HANDLE, nul);
                        g.1 = saved as isize;
                        g.2 = nul as isize;
                    }
                }
            }
            g.0 += 1;
        }
        QuietStdout
    }
}

impl Drop for QuietStdout {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let mut g = QUIET.lock().unwrap_or_else(|e| e.into_inner());
            g.0 -= 1;
            if g.0 == 0 && g.1 >= 0 {
                unsafe {
                    libc::dup2(g.1, 1);
                    libc::close(g.1);
                }
                g.1 = -1;
            }
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Console::{SetStdHandle, STD_OUTPUT_HANDLE};
            let mut g = QUIET_WIN.lock().unwrap_or_else(|e| e.into_inner());
            g.0 -= 1;
            if g.0 == 0 && g.2 != 0 {
                unsafe {
                    SetStdHandle(STD_OUTPUT_HANDLE, g.1 as _);
                    CloseHandle(g.2 as _);
                }
                g.1 = 0;
                g.2 = 0;
            }
        }
    }
}

/// A formula evaluated by xle's array evaluator instead of IronCalc.
#[derive(Clone)]
pub(crate) struct OwnCell {
    pub key: Key,
    pub formula: String,
    pub mode: crate::arrcalc::Mode,
    /// A dynamic array that already spills: its current (rows, cols). The other cells of that area hold
    /// its previous results, which it may overwrite (re-spill) as it is recomputed.
    pub spilled: Option<(u32, u32)>,
}

/// Formulas for the array evaluator, with what it needs from the workbook.
#[derive(Clone, Default)]
pub(crate) struct Own {
    pub cells: Vec<OwnCell>,
    /// (name, scope sheet, formula)
    pub names: Vec<(String, Option<String>, String)>,
}

/// Array evaluator results by cell: the result grid, or why it could not be computed.
pub(crate) type OwnResults = HashMap<Key, Result<crate::arrcalc::Grid, String>>;

type Evaluated = (Vec<CellValue>, HashSet<String>, OwnResults);

/// Evaluate `bytes` with IronCalc (and `own` with the array evaluator on top of it) and return the
/// values of `cells`. Runs on its own thread, with a timeout and panic isolation.
fn evaluate(bytes: Vec<u8>, cells: Vec<Key>, funcs: Vec<String>, own: Own) -> R<Evaluated> {
    evaluate_within(bytes, cells, funcs, own, timeout())
}

/// The array evaluator's view of an IronCalc model.
struct ModelCtx<'m, 'a> {
    m: &'m ironcalc_base::Model<'a>,
    idx: HashMap<String, u32>,
    names_of: Vec<String>,
    extents: Vec<(u32, u32)>,
    names: HashMap<String, Vec<(Option<String>, String)>>,
}

fn engine_value(m: &ironcalc_base::Model, si: u32, r: u32, c: u32) -> CellValue {
    let ty = m.get_cell_type(si, r as i32, c as i32).ok();
    match m.get_cell_value_by_index(si, r as i32, c as i32) {
        Ok(ironcalc_base::cell::CellValue::Number(n)) => CellValue::Number(n),
        Ok(ironcalc_base::cell::CellValue::Boolean(b)) => CellValue::Bool(b),
        Ok(ironcalc_base::cell::CellValue::String(x)) => {
            if matches!(ty, Some(ironcalc_base::types::CellType::ErrorValue)) {
                CellValue::Error(x)
            } else {
                CellValue::String(x)
            }
        }
        _ => CellValue::Empty,
    }
}

impl crate::arrcalc::Ctx for ModelCtx<'_, '_> {
    fn sheet_index(&self, name: &str) -> Option<usize> {
        self.idx.get(&name.to_lowercase()).map(|i| *i as usize)
    }
    fn value(&self, sheet: usize, row: u32, col: u32) -> crate::arrcalc::S {
        use crate::arrcalc::S;
        match engine_value(self.m, sheet as u32, row, col) {
            CellValue::Empty => S::Empty,
            CellValue::Number(n) => S::Num(n),
            CellValue::String(t) => S::Text(t),
            CellValue::Bool(b) => S::Bool(b),
            CellValue::Error(e) => {
                let up = e.to_ascii_uppercase();
                match crate::arrcalc::ERRORS.iter().find(|x| **x == up) {
                    Some(x) => S::Err(x),
                    None => S::unknown(),
                }
            }
        }
    }
    fn extent(&self, sheet: usize) -> (u32, u32) {
        self.extents.get(sheet).copied().unwrap_or((0, 0))
    }
    fn name(&self, name: &str, sheet: usize) -> Option<String> {
        let defs = self.names.get(&name.to_lowercase())?;
        let here = self.names_of.get(sheet).map(|s| s.to_lowercase());
        defs.iter()
            .find(|(sc, _)| sc.as_ref().map(|x| x.to_lowercase()) == here && sc.is_some())
            .or_else(|| defs.iter().find(|(sc, _)| sc.is_none()))
            .map(|(_, f)| f.clone())
    }
    fn row_hidden(&self, sheet: usize, row: u32) -> Option<bool> {
        self.m.is_row_hidden(sheet as u32, row as i32).ok()
    }
    fn is_subtotal(&self, sheet: usize, row: u32, col: u32) -> bool {
        match self.m.get_cell_formula(sheet as u32, row as i32, col as i32) {
            Ok(Some(f)) => {
                let u = f.to_ascii_uppercase();
                u.contains("SUBTOTAL(") || u.contains("AGGREGATE(")
            }
            _ => false,
        }
    }
    fn date1904(&self) -> bool {
        false
    }
}

/// Run the array evaluator over `own` on an evaluated model, feeding its results back into the model
/// (as constants) and re-evaluating until they settle, so formulas that depend on them see Excel's
/// values.
fn run_own(m: &mut ironcalc_base::Model, own: &Own) -> OwnResults {
    use crate::arrcalc::{eval_formula, Grid, S};
    let mut out: OwnResults = HashMap::new();
    if own.cells.is_empty() {
        return out;
    }
    let props = m.get_worksheets_properties();
    let idx: HashMap<String, u32> = props.iter().enumerate().map(|(i, p)| (p.name.to_lowercase(), i as u32)).collect();
    let names_of: Vec<String> = props.iter().map(|p| p.name.clone()).collect();
    let mut names: HashMap<String, Vec<(Option<String>, String)>> = HashMap::new();
    for (n, sc, f) in &own.names {
        names.entry(n.to_lowercase()).or_default().push((sc.clone(), f.trim_start_matches('=').to_string()));
    }
    // Row-major order: a chain running down a column (each formula reading the one above) settles in
    // one pass, as every result is written back before the next formula is evaluated.
    let mut order: Vec<&OwnCell> = own.cells.iter().collect();
    order.sort_by_key(|c| (idx.get(&c.key.0.to_lowercase()).copied().unwrap_or(u32::MAX), c.key.1, c.key.2));
    let write = |m: &mut ironcalc_base::Model, si: u32, c: &OwnCell, g: &Grid| {
        for i in 0..g.rows {
            for j in 0..g.cols {
                let (r, col) = ((c.key.1 as usize + i) as i32, (c.key.2 as usize + j) as i32);
                let _ = match &g.data[i * g.cols + j] {
                    S::Num(x) => m.update_cell_with_number(si, r, col, *x),
                    S::Text(t) => m.update_cell_with_text(si, r, col, t),
                    S::Bool(b) => m.update_cell_with_bool(si, r, col, *b),
                    S::Err(e) => m.set_user_input(si, r, col, e.to_string()),
                    S::Empty => m.update_cell_with_number(si, r, col, 0.0),
                };
            }
        }
    };
    // The previous results of a dynamic array are not inputs: clear them, so the spill can resize.
    for c in &order {
        let (Some((rows, cols)), Some(&si)) = (c.spilled, idx.get(&c.key.0.to_lowercase())) else { continue };
        if let Ok(ws) = m.workbook.worksheet_mut(si) {
            for i in 0..rows {
                for j in 0..cols {
                    if i + j > 0 {
                        let _ = ws.cell_clear_contents((c.key.1 + i) as i32, (c.key.2 + j) as i32);
                    }
                }
            }
        }
    }
    let mut prev: Option<OwnResults> = None;
    let mut settled = false;
    // Dynamic-array formulas: the spill size decided on first evaluation (None = blocked, one cell).
    let mut spill_size: HashMap<Key, Option<(usize, usize)>> = HashMap::new();
    for _round in 0..6 {
        let extents: Vec<(u32, u32)> = (0..names_of.len())
            .map(|i| match m.workbook.worksheet(i as u32) {
                Ok(w) => {
                    let d = w.dimension();
                    (d.max_row.max(0) as u32, d.max_column.max(0) as u32)
                }
                Err(_) => (0, 0),
            })
            .collect();
        let mut cur: OwnResults = HashMap::new();
        for c in &order {
            let Some(&si) = idx.get(&c.key.0.to_lowercase()) else {
                cur.insert(c.key.clone(), Err("unknown sheet".to_string()));
                continue;
            };
            let r = {
                let ctx = ModelCtx {
                    m,
                    idx: idx.clone(),
                    names_of: names_of.clone(),
                    extents: extents.clone(),
                    names: names.clone(),
                };
                eval_formula(&c.formula, si as usize, c.key.1, c.key.2, c.mode, &ctx)
            };
            let r = match r {
                Ok(g) if c.mode == crate::arrcalc::Mode::Dynamic => {
                    let decided = *spill_size.entry(c.key.clone()).or_insert_with(|| {
                        // Excel spills only into empty cells, and only within the sheet.
                        let fits = g.rows * g.cols > 1
                            && g.rows * g.cols <= MAX_SPILL
                            && (c.key.1 as usize + g.rows - 1) <= crate::arrcalc::MAX_ROW as usize
                            && (c.key.2 as usize + g.cols - 1) <= crate::arrcalc::MAX_COL as usize
                            && (0..g.rows).all(|i| {
                                (0..g.cols).all(|j| {
                                    let (r, col) = ((c.key.1 as usize + i) as i32, (c.key.2 as usize + j) as i32);
                                    (i == 0 && j == 0)
                                        || m.is_empty_cell(si, r, col).unwrap_or(false)
                                        // The engine's own spill of this same formula.
                                        || m.workbook.worksheet(si).ok().and_then(|w| w.cell(r, col)).is_some_and(|x| {
                                            matches!(&*x, ironcalc_base::types::Cell::SpillCell { a, .. }
                                                if *a == (c.key.1 as i32, c.key.2 as i32))
                                        })
                                })
                            });
                        fits.then_some((g.rows, g.cols))
                    });
                    match decided {
                        Some(d) if d == (g.rows, g.cols) => Ok(g),
                        Some(_) => Err("its spill size did not settle".to_string()),
                        // A formula that already spills shows #SPILL! in Excel when blocked; xle does not
                        // write that.
                        None if c.spilled.is_some() && g.rows * g.cols > 1 => {
                            Err("its result would spill over cells that are not empty (#SPILL! in Excel)".to_string())
                        }
                        // Blocked: kept as a single-cell array formula, which shows the first value.
                        None => Ok(Grid { rows: 1, cols: 1, data: vec![g.data[0].clone()] }),
                    }
                }
                x => x,
            };
            if let Ok(g) = &r {
                write(m, si, c, g);
            }
            cur.insert(c.key.clone(), r);
        }
        if prev.as_ref() == Some(&cur) {
            settled = true;
            break;
        }
        prev = Some(cur);
        // Formulas IronCalc computes from these results are recomputed.
        m.evaluate();
    }
    let mut res = prev.unwrap_or_default();
    if !settled {
        // Circular or very long dependency chains between array formulas: no value is trusted.
        for v in res.values_mut() {
            *v = Err("its value did not settle (array formulas depending on each other)".into());
        }
    }
    out.extend(res);
    out
}

fn evaluate_within(
    bytes: Vec<u8>,
    cells: Vec<Key>,
    funcs: Vec<String>,
    own: Own,
    limit: std::time::Duration,
) -> R<Evaluated> {
    isolated("xle-calc", limit, move || -> Result<Evaluated, String> {
        xle_core::check_zip_bytes(&bytes).map_err(|e| e.to_string())?;
        let wb = ironcalc::import::load_from_xlsx_bytes(&bytes, "workbook", "en", "UTC")
            .map_err(|e| format!("the evaluator cannot load this workbook: {e}"))?;
        let mut m = ironcalc_base::Model::from_workbook(wb, "en")
            .map_err(|e| format!("the evaluator cannot load this workbook: {e}"))?;
        m.evaluate();
        let own_results = run_own(&mut m, &own);
        let idx: HashMap<String, u32> =
            m.get_worksheets_properties().iter().enumerate().map(|(i, p)| (p.name.to_lowercase(), i as u32)).collect();
        let vals = cells
            .iter()
            .map(|(s, r, c)| match idx.get(&s.to_lowercase()) {
                Some(si) => engine_value(&m, *si, *r, *c),
                None => CellValue::Empty,
            })
            .collect();
        // Which functions does the engine implement? Probe each name once.
        let mut unsupported = HashSet::new();
        if !funcs.is_empty() {
            let mut p = ironcalc_base::Model::new_empty("probe", "en", "UTC", "en")?;
            for (i, f) in funcs.iter().enumerate() {
                p.set_user_input(0, i as i32 + 1, 1, format!("={f}()"))?;
            }
            p.evaluate();
            for (i, f) in funcs.iter().enumerate() {
                let v = p.get_cell_value_by_index(0, i as i32 + 1, 1).ok();
                if let Some(ironcalc_base::cell::CellValue::String(x)) = v {
                    if x.starts_with("#NAME") || x.starts_with("#N/IMPL") {
                        unsupported.insert(f.clone());
                    }
                }
            }
        }
        Ok((vals, unsupported, own_results))
    })
    .map_err(|e| match e {
        Isolated::Failed(e) => E(e),
        Isolated::TimedOut => E(format!(
            "the evaluator did not finish within {}s on this workbook (set XLE_CALC_TIMEOUT to allow more)",
            limit.as_secs()
        )),
    })
}

/// Result of [`sensitivity`]: values of the watched cells at baseline and after
/// each input was nudged (one row per input, in input order; `None` when that
/// evaluation was skipped for time).
pub struct Sensitivity {
    pub base: Vec<CellValue>,
    pub runs: Vec<Option<Vec<CellValue>>>,
    pub timed_out: bool,
}

/// Evaluate the workbook once, then once per input with that input replaced by
/// `new_values[i]`, reading `watch` each time. One engine model is loaded and
/// reused; each input is restored before the next. Stops early (remaining runs
/// `None`) after `budget`.
pub(crate) fn sensitivity(
    bytes: &[u8],
    inputs: Vec<(Key, f64, f64)>,
    watch: Vec<Key>,
    budget: std::time::Duration,
) -> R<Sensitivity> {
    let bytes = eval_copy(bytes)?;
    isolated("xle-sensitivity", timeout() + budget, move || -> Result<Sensitivity, String> {
        xle_core::check_zip_bytes(&bytes).map_err(|e| e.to_string())?;
        let wb = ironcalc::import::load_from_xlsx_bytes(&bytes, "workbook", "en", "UTC")
            .map_err(|e| format!("the evaluator cannot load this workbook: {e}"))?;
        let mut m = ironcalc_base::Model::from_workbook(wb, "en")
            .map_err(|e| format!("the evaluator cannot load this workbook: {e}"))?;
        let idx: HashMap<String, u32> =
            m.get_worksheets_properties().iter().enumerate().map(|(i, p)| (p.name.to_lowercase(), i as u32)).collect();
        let read = |m: &ironcalc_base::Model| -> Vec<CellValue> {
            watch
                .iter()
                .map(|(s, r, c)| {
                    let Some(si) = idx.get(&s.to_lowercase()) else { return CellValue::Empty };
                    match m.get_cell_value_by_index(*si, *r as i32, *c as i32) {
                        Ok(ironcalc_base::cell::CellValue::Number(n)) => CellValue::Number(n),
                        Ok(ironcalc_base::cell::CellValue::Boolean(b)) => CellValue::Bool(b),
                        Ok(ironcalc_base::cell::CellValue::String(x)) => CellValue::String(x),
                        _ => CellValue::Empty,
                    }
                })
                .collect()
        };
        let t0 = Instant::now();
        m.evaluate();
        let base = read(&m);
        let mut runs = vec![];
        let mut timed_out = false;
        for ((s, r, c), old, new) in &inputs {
            if timed_out || t0.elapsed() > budget {
                timed_out = true;
                runs.push(None);
                continue;
            }
            let Some(si) = idx.get(&s.to_lowercase()).copied() else {
                runs.push(None);
                continue;
            };
            if m.set_user_input(si, *r as i32, *c as i32, format!("{new}")).is_err() {
                runs.push(None);
                continue;
            }
            m.evaluate();
            runs.push(Some(read(&m)));
            let _ = m.set_user_input(si, *r as i32, *c as i32, format!("{old}"));
        }
        Ok(Sensitivity { base, runs, timed_out })
    })
    .map_err(|e| match e {
        Isolated::Failed(e) => E(e),
        Isolated::TimedOut => E("the evaluator did not finish in time on this workbook".into()),
    })
}

/// Values of formula cells as the evaluator computes them on `bytes` (no trust
/// gate: for checks that only need signs and magnitudes, never for reporting).
pub(crate) fn raw_values(bytes: &[u8], cells: Vec<Key>, limit: std::time::Duration) -> R<Vec<CellValue>> {
    Ok(evaluate_within(eval_copy(bytes)?, cells, vec![], Own::default(), limit)?.0)
}

/// Drop the `t` attribute of every `<c>` element with no value, formula or
/// inline string (`<c r="C2" s="6" t="n"/>`, as some non-Excel writers save
/// blank cells). Excel reads such a cell as blank; the evaluator reads a typed
/// cell without a value as 0 (or "" / FALSE), so `ISBLANK(C2)`, `C2=""` and
/// `COUNTBLANK` would come out wrong. Returns None when nothing changes.
pub(crate) fn untype_blank_cells(xml: &[u8]) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    let mut last = 0;
    let mut i = 0;
    while let Some(p) = memchr::memchr(b'<', &xml[i..]) {
        let start = i + p;
        // Element name: up to whitespace, '/' or '>'.
        let mut j = start + 1;
        while j < xml.len() && !matches!(xml[j], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>') {
            j += 1;
        }
        let name = &xml[start + 1..j];
        let is_cell = name == b"c" || name.ends_with(b":c");
        // Tag end, skipping quoted attribute values.
        let mut k = j;
        let mut quote = 0u8;
        while k < xml.len() {
            let b = xml[k];
            if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if b == b'"' || b == b'\'' {
                quote = b;
            } else if b == b'>' {
                break;
            }
            k += 1;
        }
        if k >= xml.len() {
            break;
        }
        i = k + 1;
        if !is_cell {
            continue;
        }
        let self_closing = xml[k - 1] == b'/';
        let empty = self_closing || {
            let close = [b"</".as_slice(), name, b">"].concat();
            xml[i..].starts_with(&close)
        };
        if !empty {
            continue;
        }
        // Find ` t="..."` (or t='...') among the attributes.
        let tag = &xml[j..k];
        let mut a = 0;
        while a + 3 < tag.len() {
            if matches!(tag[a], b' ' | b'\t' | b'\r' | b'\n') && tag[a + 1] == b't' && tag[a + 2] == b'=' {
                let q = tag[a + 3];
                if q == b'"' || q == b'\'' {
                    if let Some(e) = memchr::memchr(q, &tag[a + 4..]) {
                        let (from, to) = (j + a, j + a + 4 + e + 1);
                        out.extend_from_slice(&xml[last..from]);
                        last = to;
                        break;
                    }
                }
            }
            a += 1;
        }
    }
    if last == 0 {
        return None;
    }
    out.extend_from_slice(&xml[last..]);
    Some(out)
}

/// Evaluation copy with [`untype_blank_cells`] applied to every worksheet.
fn untype_blank_cells_in(bytes: &[u8], parts: &[String]) -> R<Option<Vec<u8>>> {
    use std::io::Write;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let mut fixed: HashMap<String, Vec<u8>> = HashMap::new();
    for p in parts {
        let Ok(mut f) = z.by_name(p) else { continue };
        let v = xle_core::read_entry(&mut f)?;
        if let Some(n) = untype_blank_cells(&v) {
            fixed.insert(p.clone(), n);
        }
    }
    if fixed.is_empty() {
        return Ok(None);
    }
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::with_capacity(bytes.len())));
    for i in 0..z.len() {
        let f = z.by_index_raw(i)?;
        let name = f.name()?.to_string();
        match fixed.remove(&name) {
            Some(data) => {
                drop(f);
                let opts =
                    zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
                w.start_file(name, opts)?;
                w.write_all(&data)?;
            }
            None => w.raw_copy_file(f)?,
        }
    }
    Ok(Some(w.finish()?.into_inner()))
}

/// Evaluation-only copy: blank cells saved with a type are made untyped (see
/// [`untype_blank_cells`]), and structured references inside defined names
/// (which the evaluator does not resolve) are expanded to A1 ranges. The copy
/// is never written anywhere.
fn eval_copy(bytes: &[u8]) -> R<Vec<u8>> {
    let parts: Vec<String> = Workbook::open(bytes.to_vec())?
        .sheets()
        .iter()
        .filter(|s| s.kind == SheetKind::Worksheet)
        .filter_map(|s| s.part.clone())
        .collect();
    let untyped = untype_blank_cells_in(bytes, &parts)?;
    let bytes: &[u8] = untyped.as_deref().unwrap_or(bytes);
    let mut w = Workbook::open(bytes.to_vec())?;
    let meta = Meta::load(&mut w)?;
    // Named formulas (not plain references) with structured refs expanded.
    let expand_struct = |f: &str| -> String {
        let mut out = String::new();
        let mut last = 0;
        for t in refs::scan(f) {
            let Tok::Struct(st) = t else { continue };
            let Some(tbl) = st.table.as_deref().and_then(|n| meta.find_table(n)) else { continue };
            let body = &f[st.body.0 + 1..st.body.1 - 1];
            let (col, all) = if body.eq_ignore_ascii_case("#All") {
                (None, true)
            } else if body.eq_ignore_ascii_case("#Data") || body.is_empty() {
                (None, false)
            } else if !body.contains('[') && !body.starts_with('#') {
                (Some(body.to_string()), false)
            } else {
                continue;
            };
            let Some(mut r) = (if all { Some(tbl.range) } else { tbl.data_range() }) else { continue };
            if let Some(c) = col {
                let Some(ci) = tbl.columns.iter().position(|x| x.eq_ignore_ascii_case(&c)) else { continue };
                r.first.col = tbl.range.first.col + ci as u32;
                r.last.col = r.first.col;
            }
            out.push_str(&f[last..st.start]);
            out.push_str(&format!(
                "{}!${}${}:${}${}",
                xle_core::sheets::quote_sheet_name(&tbl.sheet),
                xle_core::cellref::col_to_letters(r.first.col),
                r.first.row,
                xle_core::cellref::col_to_letters(r.last.col),
                r.last.row
            ));
            last = st.end;
        }
        out.push_str(&f[last..]);
        out
    };
    let mut inline: HashMap<String, String> = HashMap::new();
    for n in meta.names.iter().filter(|n| n.scope.is_none()) {
        let f = n.refers_to.trim().trim_start_matches('=');
        let rs = refs::refs(f);
        let plain = rs.len() == 1 && rs[0].start == 0 && rs[0].end == f.len();
        // Only names whose references are all sheet-qualified can be inlined anywhere.
        if !plain && rs.iter().all(|r| r.sheet.is_some()) && !f.is_empty() {
            inline.insert(n.name.to_lowercase(), expand_struct(f));
        }
    }
    if inline.is_empty() {
        return Ok(bytes.to_vec());
    }
    let mut changed = false;
    for s in w.sheets().to_vec() {
        if s.kind != SheetKind::Worksheet {
            continue;
        }
        for (at, c) in w.cells(&s.name)? {
            let Some(f) = c.formula else { continue };
            let mut out = String::new();
            let mut last = 0;
            for t in refs::scan(&f) {
                if let Tok::Name { start, end, name } = t {
                    if let Some(e) = inline.get(&name.to_lowercase()) {
                        out.push_str(&f[last..start]);
                        out.push('(');
                        out.push_str(e);
                        out.push(')');
                        last = end;
                    }
                }
            }
            if last > 0 {
                out.push_str(&f[last..]);
                if w.set_formula(&s.name, &at.to_a1(), &out).is_ok() {
                    changed = true;
                }
            }
        }
    }
    if !changed {
        return Ok(bytes.to_vec());
    }
    w.options.recalc_on_open = false;
    Ok(w.save()?)
}

const ERROR_LITERALS: &[&str] =
    &["#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A", "#GETTING_DATA", "#SPILL!", "#CALC!"];

fn same(a: &CellValue, b: &CellValue) -> bool {
    match (a, b) {
        (CellValue::Number(x), CellValue::Number(y)) => {
            x == y || (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1e-300) || (x - y).abs() < 1e-12
        }
        (CellValue::Error(x), CellValue::Error(y)) => {
            x.trim_end_matches(['!', '?']).eq_ignore_ascii_case(y.trim_end_matches(['!', '?']))
        }
        (CellValue::String(x), CellValue::Empty) | (CellValue::Empty, CellValue::String(x)) => x.is_empty(),
        // Some writers save an error result as text (`t="str"`, `<v>#DIV/0!</v>`); Excel shows the same error.
        (CellValue::String(x), CellValue::Error(y)) | (CellValue::Error(y), CellValue::String(x)) => {
            ERROR_LITERALS.contains(&x.to_ascii_uppercase().as_str())
                && same(&CellValue::Error(x.clone()), &CellValue::Error(y.clone()))
        }
        _ => a == b,
    }
}

/// One formula cell's outcome.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub value: Option<CellValue>,
    /// "verified" (the engine reproduced Excel's saved value for this cell
    /// before the edit), "computed" (a new or never-calculated formula, all
    /// functions supported), "volatile" (NOW/RAND…), "refused".
    pub status: &'static str,
    pub reason: Option<String>,
    pub formula: String,
    /// Excel's saved value in the file as given.
    pub cached: CellValue,
    /// The other cells of an array formula's range, with their computed values.
    pub spill: Vec<(CellRef, CellValue)>,
    /// A new formula whose result spills: rows and columns of the result.
    pub spill_dims: Option<(u32, u32)>,
}

/// Functions whose array arguments are evaluated element by element the same
/// way in Excel (every version) and in the evaluator.
const ARRAY_SAFE: &[&str] = &["SUMPRODUCT"];

/// Is `f` an array-style formula the evaluator cannot be trusted on? Returns a
/// short description of the first array operation found outside SUMPRODUCT.
/// `multi_name` says whether a defined name refers to more than one cell.
pub(crate) fn array_style(f: &str, multi_name: &dyn Fn(&str) -> bool) -> Option<String> {
    let b = f.as_bytes();
    let toks = refs::scan(f);
    // Byte mask: token spans and string literals are opaque.
    let mut opaque = vec![false; b.len()];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            let s = i;
            i += 1;
            while i < b.len() {
                if b[i] == b'"' {
                    if b.get(i + 1) == Some(&b'"') {
                        i += 2;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            i = (i + 1).min(b.len());
            opaque[s..i].iter_mut().for_each(|x| *x = true);
            continue;
        }
        i += 1;
    }
    let mut ranges: Vec<(usize, usize)> = vec![];
    let mut func_end: HashMap<usize, String> = HashMap::new();
    for t in &toks {
        let (s, e) = match t {
            Tok::Ref(r) => {
                let a = r.area;
                if r.multi_or_external || a.r1 != a.r2 || a.c1 != a.c2 {
                    ranges.push((r.start, r.end));
                }
                (r.start, r.end)
            }
            Tok::Struct(st) => {
                let body = f[st.body.0..st.body.1].to_ascii_lowercase();
                if !(body.starts_with("[@") || body.contains("#this row")) {
                    ranges.push((st.start, st.end));
                }
                (st.start, st.end)
            }
            Tok::Name { start, end, name } => {
                if multi_name(name) {
                    ranges.push((*start, *end));
                }
                (*start, *end)
            }
            Tok::Func { start, end, name } => {
                func_end.insert(*end, name.trim_start_matches("_XLFN.").trim_start_matches("_XLWS.").to_string());
                (*start, *end)
            }
        };
        opaque[s..e.min(b.len())].iter_mut().for_each(|x| *x = true);
    }
    // Parentheses: function call or plain grouping, and the innermost function at each byte.
    let mut open_of_close: HashMap<usize, usize> = HashMap::new();
    let mut is_func_open: HashMap<usize, bool> = HashMap::new();
    let mut ctx_at: Vec<Option<String>> = vec![None; b.len() + 1];
    let mut stack: Vec<(usize, Option<String>)> = vec![];
    for (i, &c) in b.iter().enumerate() {
        let cur = stack.iter().rev().find_map(|(_, f)| f.clone());
        ctx_at[i] = cur;
        if opaque[i] {
            continue;
        }
        match c {
            b'(' => {
                let func = func_end.get(&i).cloned();
                is_func_open.insert(i, func.is_some());
                stack.push((i, func));
            }
            b')' => {
                if let Some((o, _)) = stack.pop() {
                    open_of_close.insert(i, o);
                }
            }
            _ => {}
        }
    }
    // A multi-cell range given as a criteria argument (COUNTIF(A:A,C1:C3), SUMIFS(…,B:B,C11:C13)) asks
    // Excel to lift the function over the range and return an array. The evaluator gets these wrong
    // even inside SUMPRODUCT (0 for SUMIFS/COUNTIFS, a wrong sum for SUMIF), so they are never trusted.
    for (&open, name) in &func_end {
        let Some(crit) = criteria_args(name) else { continue };
        if opaque.get(open).copied().unwrap_or(true) || b.get(open) != Some(&b'(') {
            continue;
        }
        let (mut depth, mut arg, mut start) = (0usize, 0usize, open + 1);
        let mut spans: Vec<(usize, usize, usize)> = vec![];
        let mut top: HashSet<usize> = HashSet::new(); // byte offsets directly inside the call (depth 1)
        let mut i = open;
        while i < b.len() {
            if depth == 1 {
                top.insert(i);
            }
            if !opaque[i] {
                match b[i] {
                    b'(' | b'{' => depth += 1,
                    b')' | b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            spans.push((arg, start, i));
                            break;
                        }
                    }
                    b',' if depth == 1 => {
                        spans.push((arg, start, i));
                        arg += 1;
                        start = i + 1;
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        for (a, s0, e0) in spans {
            if !crit(a) {
                continue;
            }
            if let Some(&(rs, re)) = ranges.iter().find(|&&(rs, re)| rs >= s0 && re <= e0 && top.contains(&rs)) {
                return Some(format!(
                    "{} as a {name} criteria (lifted to an array)",
                    crate::util::truncate(&f[rs..re], 30)
                ));
            }
            if f[s0..e0].trim_start().starts_with('{') {
                return Some(format!("an array constant as a {name} criteria"));
            }
        }
    }
    // A multi-cell range given to a function that takes a single value (MOD(B2:B9,1), ISNUMBER(SEARCH(x,
    // C2:C9)), LEN(A1:A9)) is lifted to an array by Excel. The evaluator does not lift: it returns #VALUE!
    // or a wrong number (0 for ISNUMBER, 1 for ISERROR), inside SUMPRODUCT too. Never trusted.
    for &(s0, e0) in &ranges {
        if let Some(fname) = &ctx_at[s0] {
            let up = fname.to_ascii_uppercase();
            if !RANGE_ARGS.contains(&up.as_str()) && criteria_args(&up).is_none() {
                return Some(format!("{} passed to {up} (lifted to an array)", crate::util::truncate(&f[s0..e0], 30)));
            }
        }
    }
    let is_op = |c: u8| matches!(c, b'+' | b'-' | b'*' | b'/' | b'^' | b'&' | b'=' | b'<' | b'>' | b'%');
    let safe = |ctx: &Option<String>| ctx.as_deref().is_some_and(|n| ARRAY_SAFE.contains(&n));
    for &(s, e) in &ranges {
        // Left neighbour, skipping spaces and plain opening parentheses.
        let mut l = s;
        let left = loop {
            if l == 0 {
                break None;
            }
            l -= 1;
            match b[l] {
                b' ' => continue,
                b'(' if !opaque[l] && is_func_open.get(&l) == Some(&false) => continue,
                c => break Some(c),
            }
        };
        let mut r = e;
        let right = loop {
            if r >= b.len() {
                break None;
            }
            match b[r] {
                b' ' => r += 1,
                b')' if !opaque[r] && open_of_close.get(&r).is_some_and(|o| is_func_open.get(o) == Some(&false)) => {
                    r += 1
                }
                c => break Some(c),
            }
        };
        let left_op = left.is_some_and(|c| is_op(c) && !opaque[l]);
        let right_op = right.is_some_and(|c| is_op(c) && !opaque[r]);
        if (left_op || right_op) && !safe(&ctx_at[s]) {
            let op = if right_op { b[r] } else { b[l] };
            return Some(format!("{} used with {} as an array", crate::util::truncate(&f[s..e], 30), op as char));
        }
    }
    for (i, &c) in b.iter().enumerate() {
        if c == b'{' && !opaque[i] && !safe(&ctx_at[i]) {
            return Some("an array constant {…}".to_string());
        }
    }
    None
}

/// Functions that take ranges natively (aggregates, lookups, reference functions): a range argument is
/// not lifted to an array. Any other function given a multi-cell range is (see `array_style`).
const RANGE_ARGS: &[&str] = &[
    "SUM",
    "SUMPRODUCT",
    "PRODUCT",
    "SUMSQ",
    "SUMX2MY2",
    "SUMX2PY2",
    "SUMXMY2",
    "MAX",
    "MIN",
    "MAXA",
    "MINA",
    "COUNT",
    "COUNTA",
    "COUNTBLANK",
    "AVERAGE",
    "AVERAGEA",
    "MEDIAN",
    "MODE",
    "MODE.SNGL",
    "MODE.MULT",
    "STDEV",
    "STDEV.S",
    "STDEV.P",
    "STDEVA",
    "STDEVP",
    "STDEVPA",
    "VAR",
    "VAR.S",
    "VAR.P",
    "VARA",
    "VARP",
    "VARPA",
    "LARGE",
    "SMALL",
    "RANK",
    "RANK.EQ",
    "RANK.AVG",
    "PERCENTILE",
    "PERCENTILE.INC",
    "PERCENTILE.EXC",
    "QUARTILE",
    "QUARTILE.INC",
    "QUARTILE.EXC",
    "PERCENTRANK",
    "PERCENTRANK.INC",
    "PERCENTRANK.EXC",
    "GEOMEAN",
    "HARMEAN",
    "AVEDEV",
    "DEVSQ",
    "KURT",
    "SKEW",
    "TRIMMEAN",
    "CORREL",
    "COVAR",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "PEARSON",
    "RSQ",
    "SLOPE",
    "INTERCEPT",
    "STEYX",
    "FORECAST",
    "FORECAST.LINEAR",
    "TREND",
    "GROWTH",
    "LINEST",
    "LOGEST",
    "FREQUENCY",
    "MMULT",
    "MDETERM",
    "MINVERSE",
    "TRANSPOSE",
    "NPV",
    "XNPV",
    "IRR",
    "XIRR",
    "MIRR",
    "SUBTOTAL",
    "AGGREGATE",
    "INDEX",
    "MATCH",
    "XMATCH",
    "LOOKUP",
    "VLOOKUP",
    "HLOOKUP",
    "XLOOKUP",
    "OFFSET",
    "INDIRECT",
    "ROWS",
    "COLUMNS",
    "ROW",
    "COLUMN",
    "AREAS",
    "CELL",
    "ISREF",
    "CHOOSE",
    "FILTER",
    "SORT",
    "SORTBY",
    "UNIQUE",
    "TAKE",
    "DROP",
    "CHOOSEROWS",
    "CHOOSECOLS",
    "HSTACK",
    "VSTACK",
    "TOCOL",
    "TOROW",
    "WRAPROWS",
    "WRAPCOLS",
    "EXPAND",
    "TEXTJOIN",
    "CONCAT",
    "AND",
    "OR",
    "XOR",
    "NETWORKDAYS",
    "NETWORKDAYS.INTL",
    "WORKDAY",
    "WORKDAY.INTL",
    "SERIESSUM",
    "PROB",
    "MAXIFS",
    "MINIFS",
    "DSUM",
    "DCOUNT",
    "DCOUNTA",
    "DAVERAGE",
    "DMAX",
    "DMIN",
    "DGET",
    "DPRODUCT",
    "DSTDEV",
    "DSTDEVP",
    "DVAR",
    "DVARP",
    "GETPIVOTDATA",
    "HYPERLINK",
    "LET",
    "LAMBDA",
    "MAP",
    "REDUCE",
    "SCAN",
    "BYROW",
    "BYCOL",
    "MAKEARRAY",
    "SEQUENCE",
    "RANDARRAY",
    "ARRAYTOTEXT",
];

/// Which (0-based) arguments of a conditional aggregate are criteria.
fn criteria_args(name: &str) -> Option<fn(usize) -> bool> {
    match name.to_ascii_uppercase().as_str() {
        "COUNTIF" | "SUMIF" | "AVERAGEIF" => Some(|a| a == 1),
        "COUNTIFS" => Some(|a| a % 2 == 1),
        "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => Some(|a| a >= 2 && a % 2 == 0),
        // XLOOKUP(lookup_values, …) with several lookup values returns one result each.
        "XLOOKUP" => Some(|a| a == 0),
        _ => None,
    }
}

// A defined name is a multi-cell range (a plain reference or table column),
// or a named formula that is itself array-style.
pub(crate) fn name_is_multi(meta: &Meta, n: &str, depth: u8) -> bool {
    let Some(d) = meta.find_name(n, None) else { return false };
    let t = d.refers_to.trim().trim_start_matches('=');
    let toks = refs::scan(t);
    match toks.as_slice() {
        [Tok::Ref(r)] if r.start == 0 && r.end == t.len() => {
            let a = r.area;
            a.r1 != a.r2 || a.c1 != a.c2
        }
        [Tok::Struct(st)] if st.start == 0 && st.end == t.len() => {
            let body = t[st.body.0..st.body.1].to_ascii_lowercase();
            !(body.starts_with("[@") || body.contains("#this row"))
        }
        _ => depth < 3 && array_style(t, &|m: &str| name_is_multi(meta, m, depth + 1)).is_some(),
    }
}

pub struct Calc {
    pub cells: BTreeMap<(usize, CellRef), Outcome>,
    pub sheet_names: Vec<String>,
    /// Refused cells whose inputs changed and whose saved value is therefore stale.
    pub stale: HashSet<(usize, CellRef)>,
}

/// A precedent of a formula: a sheet area, or "anything" (dynamic reference).
pub(crate) enum Prec {
    Area(usize, Range),
    Dynamic,
}

/// The cells a structured reference reads: `Table[Column]` is that column's data
/// rows; any other form (`[#All]`, `[[#Totals],[X]]`, `[@X]`, column spans, escaped
/// names) conservatively reads the whole table.
fn struct_area(t: &crate::meta::TableInfo, body: &str) -> Range {
    let inner = body.strip_prefix('[').and_then(|b| b.strip_suffix(']')).unwrap_or("");
    if inner.is_empty() || inner.contains(['[', ']', '#', '@', ':', '\'']) {
        return t.range;
    }
    let Some(ci) = t.columns.iter().position(|c| c.eq_ignore_ascii_case(inner.trim())) else { return t.range };
    let Some(d) = t.data_range() else { return t.range };
    let col = t.range.first.col + ci as u32;
    Range { first: CellRef { row: d.first.row, col }, last: CellRef { row: d.last.row, col } }
}

pub(crate) fn precedents(f: &str, own: usize, names: &[String], meta: &Meta, depth: u8) -> Vec<Prec> {
    let sheet_idx = |n: &str| names.iter().position(|s| s.eq_ignore_ascii_case(n));
    let mut out = vec![];
    for t in refs::scan(f) {
        match t {
            Tok::Ref(r) => {
                if r.multi_or_external {
                    out.push(Prec::Dynamic);
                    continue;
                }
                let si = match &r.sheet {
                    Some(s) => match sheet_idx(s) {
                        Some(i) => i,
                        None => continue,
                    },
                    None => own,
                };
                let a = r.area;
                out.push(Prec::Area(
                    si,
                    Range { first: CellRef { row: a.r1, col: a.c1 }, last: CellRef { row: a.r2, col: a.c2 } },
                ));
            }
            Tok::Struct(s) => {
                let t = match &s.table {
                    Some(n) => meta.find_table(n),
                    None => None,
                };
                match t {
                    Some(t) => {
                        if let Some(i) = sheet_idx(&t.sheet) {
                            out.push(Prec::Area(i, struct_area(t, f.get(s.body.0..s.body.1).unwrap_or(""))));
                        }
                    }
                    // Unqualified [@Col]: the table containing the cell; be conservative.
                    None => {
                        out.extend(meta.tables.iter().filter_map(|t| Some(Prec::Area(sheet_idx(&t.sheet)?, t.range))))
                    }
                }
            }
            Tok::Func { name, .. } => {
                let n = name.trim_start_matches("_XLFN.").trim_start_matches("_XLWS.");
                if DYNAMIC[..2].contains(&n) {
                    out.push(Prec::Dynamic);
                }
            }
            Tok::Name { name, .. } => {
                if depth > 4 {
                    out.push(Prec::Dynamic);
                    continue;
                }
                if let Some(d) = meta.find_name(&name, names.get(own).map(String::as_str)) {
                    let own2 = d.scope.as_deref().and_then(sheet_idx).unwrap_or(own);
                    out.extend(precedents(d.refers_to.trim_start_matches('='), own2, names, meta, depth + 1));
                }
            }
        }
    }
    out
}

/// Functions that return arrays in Excel 365 (their results spill).
const SPILLING: &[&str] = &[
    "FILTER",
    "SORT",
    "SORTBY",
    "UNIQUE",
    "SEQUENCE",
    "RANDARRAY",
    "TRANSPOSE",
    "TEXTSPLIT",
    "VSTACK",
    "HSTACK",
    "TOCOL",
    "TOROW",
    "CHOOSECOLS",
    "CHOOSEROWS",
    "TAKE",
    "DROP",
    "EXPAND",
    "WRAPROWS",
    "WRAPCOLS",
];

/// Does the formula use a function that returns an array (a dynamic-array function)?
pub(crate) fn dynamic_functions(f: &str) -> bool {
    refs::functions(f).iter().any(|n| SPILLING.contains(&n.as_str()))
}

/// Largest spill written (cells).
const MAX_SPILL: usize = 100_000;

/// Functions the array evaluator implements that IronCalc does not: formulas using them go to the
/// array evaluator even when they are not array-style.
/// WORKDAY/NETWORKDAYS are here too: IronCalc returns #VALUE! when the holiday range has a blank cell.
const OWN_ONLY: &[&str] = &["AGGREGATE", "WORKDAY", "NETWORKDAYS"];

/// Which formulas the array evaluator takes, and how they fill cells.
/// - every array formula (`t="array"`) over more than one cell;
/// - a single-cell array formula that is array-style or uses a function only it implements;
/// - a plain formula that is not array-style but uses such a function (its array and legacy
///   evaluation agree, as nothing in it is lifted).
///
/// Plain array-style formulas stay with IronCalc and the trust gate: Excel evaluates those with
/// implicit intersection, which this evaluator does not model.
///
/// A single-cell array formula in `fresh` (written by this edit) is evaluated as a dynamic array: its
/// whole result is kept, and spills when it is larger than one cell.
pub(crate) fn own_cells(
    w: &mut Workbook,
    formulas: &[(Key, String, CellValue)],
    meta: &Meta,
    fresh: &HashSet<Key>,
) -> R<Own> {
    let mut own = Own::default();
    if meta.date1904 {
        return Ok(own);
    }
    let multi_name = |n: &str| name_is_multi(meta, n, 0);
    let mut arrays: HashMap<String, HashMap<CellRef, Range>> = HashMap::new();
    let mut spilling: HashSet<Key> = HashSet::new();
    for s in w.sheets().to_vec() {
        if s.kind == SheetKind::Worksheet {
            arrays.insert(s.name.clone(), w.array_formulas(&s.name)?.into_iter().collect());
            spilling.extend(w.dynamic_array_masters(&s.name)?.into_iter().map(|at| (s.name.clone(), at.row, at.col)));
        }
    }
    for ((sh, r, c), f, cached) in formulas {
        let at = CellRef { row: *r, col: *c };
        let key = (sh.clone(), *r, *c);
        let range = arrays.get(sh).and_then(|m| m.get(&at)).copied();
        let own_only = refs::functions(f).iter().any(|n| OWN_ONLY.contains(&n.as_str()));
        // A dynamic-array formula (Excel 365 spill, `cm` on its cell) keeps its whole result, whatever
        // its current spill range. So does a dynamic-array function in a single-cell array formula
        // with no saved result: one xle wrote without computing it (Excel always saves a result).
        let dynamic = spilling.contains(&key)
            || fresh.contains(&key)
            || (*cached == CellValue::Empty && dynamic_functions(f) && range.is_some_and(|rg| rg.first == rg.last));
        let mode = match range {
            Some(_) if dynamic && dynamic_functions(f) => Some(crate::arrcalc::Mode::Dynamic),
            Some(rg) if rg.first != rg.last => Some(crate::arrcalc::Mode::Cse {
                rows: rg.last.row - rg.first.row + 1,
                cols: rg.last.col - rg.first.col + 1,
            }),
            Some(_) if own_only || dynamic_functions(f) || array_style(f, &multi_name).is_some() => Some(if dynamic {
                crate::arrcalc::Mode::Dynamic
            } else {
                crate::arrcalc::Mode::Cse { rows: 1, cols: 1 }
            }),
            Some(_) => None,
            None => (own_only && array_style(f, &multi_name).is_none())
                .then_some(crate::arrcalc::Mode::Cse { rows: 1, cols: 1 }),
        };
        if let Some(mode) = mode {
            let spilled = range
                .filter(|rg| mode == crate::arrcalc::Mode::Dynamic && rg.first != rg.last)
                .map(|rg| (rg.last.row - rg.first.row + 1, rg.last.col - rg.first.col + 1));
            own.cells.push(OwnCell { key: (sh.clone(), *r, *c), formula: f.clone(), mode, spilled });
        }
    }
    if !own.cells.is_empty() {
        own.names = meta.names.iter().map(|n| (n.name.clone(), n.scope.clone(), n.refers_to.clone())).collect();
    }
    Ok(own)
}

fn grid_cell(v: &crate::arrcalc::S) -> CellValue {
    use crate::arrcalc::S;
    match v {
        S::Empty => CellValue::Empty,
        S::Num(n) => CellValue::Number(*n),
        S::Text(t) => CellValue::String(t.clone()),
        S::Bool(b) => CellValue::Bool(*b),
        S::Err(e) => CellValue::Error(e.to_string()),
    }
}

/// Evaluate `after` (the workbook after edits) and decide which formula
/// results can be trusted, using `before` (as opened) as the baseline.
pub fn run(before: &[u8], after: &[u8]) -> R<Calc> {
    let mut wa = Workbook::open(before.to_vec())?;
    let mut wb = Workbook::open(after.to_vec())?;
    let meta = Meta::load(&mut wb)?;
    let meta_a = Meta::load(&mut wa)?;
    let names = wb.sheet_names();
    // Formula cells of both files.
    let collect = |w: &mut Workbook| -> R<Vec<(Key, String, CellValue)>> {
        let mut v = vec![];
        for s in w.sheets().to_vec() {
            if s.kind != SheetKind::Worksheet {
                continue;
            }
            for (at, c) in w.cells(&s.name)? {
                if let Some(f) = c.formula {
                    v.push(((s.name.clone(), at.row, at.col), f, c.value));
                }
            }
        }
        Ok(v)
    };
    let fa = collect(&mut wa)?;
    let fb = collect(&mut wb)?;
    let old_formulas: HashMap<&Key, &String> = fa.iter().map(|(k, f, _)| (k, f)).collect();
    let fresh: HashSet<Key> =
        fb.iter().filter(|(k, f, _)| old_formulas.get(k) != Some(&f)).map(|(k, _, _)| k.clone()).collect();
    let own_a = own_cells(&mut wa, &fa, &meta_a, &HashSet::new())?;
    let own_b = own_cells(&mut wb, &fb, &meta, &fresh)?;
    let dynamic: HashSet<Key> =
        own_b.cells.iter().filter(|c| c.mode == crate::arrcalc::Mode::Dynamic).map(|c| c.key.clone()).collect();
    // Current extent (rows, cols) of each array formula: a dynamic one whose result has another size is re-spilled.
    let mut extent: HashMap<Key, (usize, usize)> = HashMap::new();
    for s in wb.sheets().to_vec() {
        if s.kind == SheetKind::Worksheet {
            for (at, rg) in wb.array_formulas(&s.name)? {
                let dims = ((rg.last.row - rg.first.row + 1) as usize, (rg.last.col - rg.first.col + 1) as usize);
                extent.insert((s.name.clone(), at.row, at.col), dims);
            }
        }
    }
    let mut funcs: Vec<String> = fb.iter().flat_map(|(_, f, _)| refs::functions(f)).collect();
    funcs.sort();
    funcs.dedup();
    // Baseline: does the engine reproduce Excel on the file as opened?
    let (base, _, own_base) = evaluate(eval_copy(before)?, fa.iter().map(|x| x.0.clone()).collect(), vec![], own_a)?;
    let mut baseline: HashMap<Key, (String, bool, bool, CellValue)> = HashMap::new(); // formula, has cache, matched, engine value
    for ((k, f, cached), got) in fa.iter().zip(&base) {
        let has = *cached != CellValue::Empty;
        // An array formula the array evaluator could not compute has no engine value to compare.
        let got = match own_base.get(k) {
            Some(Err(_)) => CellValue::Error(crate::arrcalc::UNKNOWN.into()),
            _ => got.clone(),
        };
        baseline.insert(k.clone(), (f.clone(), has, has && same(&got, cached), got));
    }
    let (vals, unsupported, own_res) =
        evaluate(eval_copy(after)?, fb.iter().map(|x| x.0.clone()).collect(), funcs, own_b)?;
    let idx_of = |s: &str| names.iter().position(|n| n.eq_ignore_ascii_case(s)).unwrap_or(0);

    let mut cells: BTreeMap<(usize, CellRef), Outcome> = BTreeMap::new();
    let mut bad: HashMap<usize, Vec<CellRef>> = HashMap::new();
    let mut array_verified: Vec<(usize, CellRef)> = vec![];
    let mut array_why: HashMap<(usize, CellRef), String> = HashMap::new();
    let multi_name = |n: &str| name_is_multi(&meta, n, 0);
    for (((s, r, c), f, cached), v) in fb.iter().zip(vals) {
        let key = (idx_of(s), CellRef { row: *r, col: *c });
        let fns = refs::functions(f);
        let own = own_res.get(&(s.clone(), *r, *c));
        let mut o = Outcome {
            value: Some(v),
            status: "computed",
            reason: None,
            formula: f.clone(),
            cached: cached.clone(),
            spill: vec![],
            spill_dims: None,
        };
        if let Some(Ok(g)) = own {
            o.value = Some(grid_cell(&g.data[0]));
            let k = (s.clone(), *r, *c);
            if dynamic.contains(&k) && extent.get(&k).copied().unwrap_or((1, 1)) != (g.rows, g.cols) {
                o.spill_dims = Some((g.rows as u32, g.cols as u32));
            }
            for i in 0..g.rows {
                for j in 0..g.cols {
                    if i + j > 0 {
                        o.spill.push((
                            CellRef { row: *r + i as u32, col: *c + j as u32 },
                            grid_cell(&g.data[i * g.cols + j]),
                        ));
                    }
                }
            }
        }
        if let Some(Err(why)) = own {
            o.status = "refused";
            o.reason =
                Some(format!("array formula xle cannot compute with confidence ({why}); Excel calculates it on open"));
        } else if let Some(u) = fns
            .iter()
            .find(|n| own.is_none() && (unsupported.contains(*n) || unsupported.contains(&format!("_XLFN.{n}"))))
        {
            o.status = "refused";
            o.reason = Some(format!("uses {u}, which the evaluator does not implement"));
        } else if fns.iter().any(|n| VOLATILE.contains(&n.as_str())) {
            o.status = "volatile";
        } else if let Some((bf, has, matched, got)) = baseline.get(&(s.clone(), *r, *c)) {
            if bf == f && *has {
                if *matched {
                    o.status = "verified";
                } else {
                    o.status = "refused";
                    o.reason = Some(format!(
                        "the evaluator disagrees with Excel on the file as saved (Excel: {}, evaluator: {})",
                        crate::util::brief_text(&value_json(cached, None, &meta)),
                        crate::util::brief_text(&value_json(got, None, &meta))
                    ));
                }
            }
        }
        // The evaluator's own error codes (#CIRC!, #ERROR!, #N/IMPL!…) are not Excel error
        // values: storing one makes Excel repair the file. Leave those cells to Excel.
        if o.status == "computed" || o.status == "verified" {
            if let Some(CellValue::Error(e)) = &o.value {
                if !crate::arrcalc::ERRORS.contains(&e.to_ascii_uppercase().as_str()) {
                    o.status = "refused";
                    o.reason = Some(if e.eq_ignore_ascii_case("#CIRC!") {
                        "circular reference: the formula depends on its own result; Excel reports it when the file is opened".to_string()
                    } else {
                        format!("the evaluator returned {e}, which is not an Excel error value; Excel calculates it on open")
                    });
                }
            }
        }
        // Formulas computed by the array evaluator have Excel's array semantics: no array-style gate.
        if own.is_none() && (o.status == "computed" || o.status == "verified") {
            if let Some(why) = array_style(f, &multi_name) {
                if o.status == "computed" {
                    o.status = "refused";
                    o.reason = Some(format!(
                        "array-style formula ({why}): the evaluator's array results can differ from Excel's outside SUMPRODUCT; Excel calculates it on open. For a value now, use SUMIFS/COUNTIFS/MAXIFS/INDEX-MATCH or SUMPRODUCT"
                    ));
                } else {
                    array_verified.push(key);
                }
                array_why.insert(key, why);
            }
        }
        if o.status == "refused" {
            o.value = None;
            o.spill.clear();
            o.spill_dims = None;
            bad.entry(key.0).or_default().push(key.1);
        }
        cells.insert(key, o);
    }
    // Array-style formulas that matched Excel on the saved file stay trusted
    // only if nothing they read (directly or through other formulas) changed.
    if !array_verified.is_empty() {
        let affected = affected_cells(&mut wa, &mut wb, &names, &cells, &meta)?;
        for k in array_verified {
            if affected.contains(&k) {
                let o = cells.get_mut(&k).unwrap();
                o.status = "refused";
                o.value = None;
                o.spill.clear();
                o.spill_dims = None;
                o.reason = Some(format!(
                    "array-style formula ({}) whose inputs changed; the evaluator matched Excel on the saved inputs but its array results are not proven for new ones. Excel calculates it on open",
                    array_why.get(&k).cloned().unwrap_or_default()
                ));
                bad.entry(k.0).or_default().push(k.1);
            }
        }
    }
    // Propagate distrust to dependents.
    let precs: HashMap<(usize, CellRef), Vec<Prec>> =
        cells.iter().map(|(k, o)| (*k, precedents(&o.formula, k.0, &names, &meta, 0))).collect();
    loop {
        let any_bad = bad.values().any(|v| !v.is_empty());
        let mut newly = vec![];
        for (k, o) in cells.iter() {
            if o.status == "refused" {
                continue;
            }
            let hit = precs[k].iter().find_map(|p| match p {
                Prec::Dynamic if any_bad => Some(
                    "a dynamic reference (INDIRECT/OFFSET/external) while other cells could not be computed"
                        .to_string(),
                ),
                Prec::Dynamic => None,
                Prec::Area(si, r) => bad.get(si).and_then(|v| v.iter().find(|c| r.contains(**c))).map(|c| {
                    format!("depends on {}!{}, which could not be computed", quote_sheet(&names[*si]), c.to_a1())
                }),
            });
            if let Some(h) = hit {
                newly.push((*k, h));
            }
        }
        if newly.is_empty() {
            break;
        }
        for (k, h) in newly {
            let o = cells.get_mut(&k).unwrap();
            o.status = "refused";
            o.value = None;
            o.spill.clear();
            o.spill_dims = None;
            o.reason = Some(h);
            bad.entry(k.0).or_default().push(k.1);
        }
    }
    // Refused cells whose inputs changed: their saved value is stale. A reader that trusts cached values
    // (LibreOffice does not recalculate a file saved by Excel) would show it; write_cached drops it instead.
    let mut stale = HashSet::new();
    if cells.values().any(|o| o.status == "refused" && o.cached != CellValue::Empty) {
        let affected = affected_cells(&mut wa, &mut wb, &names, &cells, &meta)?;
        stale = cells
            .iter()
            .filter(|(k, o)| o.status == "refused" && o.cached != CellValue::Empty && affected.contains(k))
            .map(|(k, _)| *k)
            .collect();
    }
    Ok(Calc { cells, sheet_names: names, stale })
}

/// Empty the cached values of the other cells of the array formula at `at` (a spill or legacy array
/// range), which hold its results.
fn clear_array_members(w: &mut Workbook, sheet: &str, at: CellRef) -> R<()> {
    let Some((_, rg)) = w.array_formulas(sheet)?.into_iter().find(|(m, rg)| *m == at && rg.first != rg.last) else {
        return Ok(());
    };
    for (c, cell) in w.cells_in(sheet, rg)? {
        if c != at && cell.value != CellValue::Empty {
            let _ = w.set_cached_value(sheet, &c.to_a1(), CellValue::Empty);
        }
    }
    Ok(())
}

/// Formula cells whose inputs changed between `before` and `after`: a value or
/// formula edit on a sheet, propagated through formula precedents.
fn affected_cells(
    wa: &mut Workbook,
    wb: &mut Workbook,
    names: &[String],
    cells: &BTreeMap<(usize, CellRef), Outcome>,
    meta: &Meta,
) -> R<HashSet<(usize, CellRef)>> {
    let mut changed: HashMap<usize, Vec<CellRef>> = HashMap::new();
    let mut any = false;
    for (si, name) in names.iter().enumerate() {
        let Some(s) = wb.sheets().iter().find(|s| &s.name == name).cloned() else { continue };
        if s.kind != SheetKind::Worksheet {
            continue;
        }
        let pb = wb.read_part(s.part.as_deref().unwrap_or(""))?;
        let pa = match wa.sheets().iter().find(|x| x.name.eq_ignore_ascii_case(name)).and_then(|x| x.part.clone()) {
            Some(p) => wa.read_part(&p)?,
            None => None,
        };
        if pa == pb {
            continue;
        }
        let ca: HashMap<CellRef, (CellValue, Option<String>)> = match pa {
            Some(_) => wa.cells(name)?.into_iter().map(|(at, c)| (at, (c.value, c.formula))).collect(),
            None => HashMap::new(),
        };
        let cb: HashMap<CellRef, (CellValue, Option<String>)> =
            wb.cells(name)?.into_iter().map(|(at, c)| (at, (c.value, c.formula))).collect();
        for (at, (v, f)) in &cb {
            match ca.get(at) {
                Some((va, fa)) if fa == f && (f.is_some() || same(va, v)) => {}
                _ => changed.entry(si).or_default().push(*at),
            }
        }
        for at in ca.keys().filter(|at| !cb.contains_key(at)) {
            changed.entry(si).or_default().push(*at);
        }
        any |= changed.get(&si).is_some_and(|v| !v.is_empty());
    }
    let formulas: Vec<((usize, CellRef), &str)> = cells.iter().map(|(k, o)| (*k, o.formula.as_str())).collect();
    Ok(propagate(&changed, any, &formulas, names, meta))
}

/// Dirty cells per (sheet, column), for fast "does this area hold a dirty cell" checks.
#[derive(Default)]
struct Dirty {
    cols: HashMap<(usize, u32), std::collections::BTreeSet<u32>>,
    by_sheet: HashMap<usize, std::collections::BTreeSet<u32>>,
}

impl Dirty {
    fn add(&mut self, si: usize, c: CellRef) {
        self.cols.entry((si, c.col)).or_default().insert(c.row);
        self.by_sheet.entry(si).or_default().insert(c.col);
    }
    fn hits(&self, si: usize, r: &Range) -> bool {
        let Some(cols) = self.by_sheet.get(&si) else { return false };
        cols.range(r.first.col..=r.last.col).any(|col| {
            self.cols.get(&(si, *col)).is_some_and(|rows| rows.range(r.first.row..=r.last.row).next().is_some())
        })
    }
}

/// Formula cells (from `formulas`) that read a changed cell, directly or through other formulas.
/// Changed formula cells themselves are included.
pub(crate) fn propagate(
    changed: &HashMap<usize, Vec<CellRef>>,
    any: bool,
    formulas: &[((usize, CellRef), &str)],
    names: &[String],
    meta: &Meta,
) -> HashSet<(usize, CellRef)> {
    let fset: HashSet<(usize, CellRef)> = formulas.iter().map(|(k, _)| *k).collect();
    let mut out: HashSet<(usize, CellRef)> =
        changed.iter().flat_map(|(si, v)| v.iter().map(move |c| (*si, *c))).filter(|k| fset.contains(k)).collect();
    if !any {
        return out;
    }
    let mut dirty = Dirty::default();
    for (si, v) in changed {
        for c in v {
            dirty.add(*si, *c);
        }
    }
    // Row-major order: chains that run down a column (running totals) settle in one pass.
    let mut precs: Vec<((usize, CellRef), Vec<Prec>)> =
        formulas.iter().map(|(k, f)| (*k, precedents(f, k.0, names, meta, 0))).collect();
    precs.sort_by_key(|((si, c), _)| (*si, c.row, c.col));
    for _pass in 0..200 {
        let mut grew = false;
        for (k, ps) in &precs {
            if out.contains(k) {
                continue;
            }
            let hit = ps.iter().any(|p| match p {
                Prec::Dynamic => true,
                Prec::Area(si, r) => dirty.hits(*si, r),
            });
            if hit {
                out.insert(*k);
                dirty.add(k.0, k.1);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    out
}

/// After an edit with `--no-recalc` (or when evaluation fails): drop the cached value of every formula cell whose inputs changed.
/// Excel recalculates on open anyway; a reader that trusts cached values (LibreOffice does not
/// recalculate a file saved by Excel) then computes the cell instead of showing a stale number.
/// Returns the new bytes and the cells cleared (none: `after` unchanged).
pub fn clear_stale(before: &[u8], after: &[u8]) -> R<(Vec<u8>, Vec<String>)> {
    let mut wa = Workbook::open(before.to_vec())?;
    let mut wb = Workbook::open(after.to_vec())?;
    let meta = Meta::load(&mut wb)?;
    let names = wb.sheet_names();
    let mut cells: BTreeMap<(usize, CellRef), Outcome> = BTreeMap::new();
    for (si, name) in names.iter().enumerate() {
        let Some(s) = wb.sheets().iter().find(|s| &s.name == name).cloned() else { continue };
        if s.kind != SheetKind::Worksheet {
            continue;
        }
        for (at, c) in wb.cells(name)? {
            if let Some(f) = c.formula {
                cells.insert(
                    (si, at),
                    Outcome {
                        value: None,
                        status: "computed",
                        reason: None,
                        formula: f,
                        cached: c.value,
                        spill: vec![],
                        spill_dims: None,
                    },
                );
            }
        }
    }
    if cells.is_empty() {
        return Ok((after.to_vec(), vec![]));
    }
    let affected = affected_cells(&mut wa, &mut wb, &names, &cells, &meta)?;
    let mut cleared = vec![];
    let mut w = Workbook::open(after.to_vec())?;
    let mut keys: Vec<_> = affected.into_iter().collect();
    keys.sort_by_key(|(si, c)| (*si, c.row, c.col));
    for k in keys {
        let o = &cells[&k];
        if o.cached == CellValue::Empty {
            continue;
        }
        let sheet = &names[k.0];
        if w.set_cached_value(sheet, &k.1.to_a1(), CellValue::Empty).is_ok() {
            cleared.push(format!("{}!{}", quote_sheet(sheet), k.1.to_a1()));
        }
        // The other cells of an array formula's range (a spill) hold its results too.
        clear_array_members(&mut w, sheet, k.1)?;
    }
    if cleared.is_empty() {
        return Ok((after.to_vec(), cleared));
    }
    Ok((w.save()?, cleared))
}

impl Calc {
    pub fn counts(&self) -> Value {
        let mut m: BTreeMap<&str, usize> = BTreeMap::new();
        for o in self.cells.values() {
            *m.entry(o.status).or_default() += 1;
        }
        json!(m)
    }

    fn cell_json(&self, k: &(usize, CellRef), o: &Outcome, meta: &Meta, style: Option<u32>) -> Value {
        let mut m = Map::new();
        m.insert("cell".into(), json!(format!("{}!{}", quote_sheet(&self.sheet_names[k.0]), k.1.to_a1())));
        m.insert("formula".into(), json!(format!("={}", o.formula)));
        match &o.value {
            Some(v) => m.insert("value".into(), value_json(v, style, meta)),
            None => m.insert("value".into(), Value::Null),
        };
        m.insert("status".into(), json!(o.status));
        if let Some(r) = &o.reason {
            m.insert("reason".into(), json!(r));
        }
        if o.value.as_ref().is_some_and(|v| !same(v, &o.cached)) && o.cached != CellValue::Empty {
            m.insert("saved_value".into(), value_json(&o.cached, style, meta));
        }
        Value::Object(m)
    }
}

/// What-if / report: values of `targets` (or of every formula whose value
/// differs from the saved one) after `edits`, without writing anything.
pub fn report(before: &[u8], after: &[u8], targets: &[String], sheet: Option<&str>, max: usize) -> R<Value> {
    let c = run(before, after)?;
    let mut w = Workbook::open(after.to_vec())?;
    let meta = Meta::load(&mut w)?;
    let mut out = vec![];
    if targets.is_empty() {
        for (k, o) in &c.cells {
            let changed = match &o.value {
                Some(v) => !same(v, &o.cached),
                None => true,
            };
            if changed && out.len() < max {
                let st = w.get_cell(&c.sheet_names[k.0], &k.1.to_a1()).ok().and_then(|x| x.style);
                out.push(c.cell_json(k, o, &meta, st));
            }
        }
    } else {
        for t in targets {
            let res = crate::read::resolve(&mut w, &meta, t, sheet).map_err(|e| E(format!("{t}: {e}")))?;
            let si = c.sheet_names.iter().position(|n| *n == res.sheet).unwrap_or(0);
            let r = res.range;
            if (r.last.row - r.first.row + 1) as usize * (r.last.col - r.first.col + 1) as usize > 10_000 {
                return err(format!("{t}: target too large; name fewer cells"));
            }
            for row in r.first.row..=r.last.row {
                for col in r.first.col..=r.last.col {
                    if out.len() >= max {
                        break;
                    }
                    let at = CellRef { row, col };
                    let cell = w.get_cell(&res.sheet, &at.to_a1())?;
                    match c.cells.get(&(si, at)) {
                        Some(o) => out.push(c.cell_json(&(si, at), o, &meta, cell.style)),
                        None if cell.value != CellValue::Empty || r.first == r.last => out.push(json!({
                            "cell": format!("{}!{}", quote_sheet(&res.sheet), at.to_a1()),
                            "value": value_json(&cell.value, cell.style, &meta),
                            "status": "input",
                        })),
                        None => {}
                    }
                }
            }
        }
    }
    Ok(json!({"cells": out, "formulas": c.counts()}))
}

/// Write the trusted results as cached values into `after`. A refused cell keeps
/// its old cached value only while its inputs are unchanged; a stale one is
/// dropped (Excel recalculates everything on open anyway).
pub fn write_cached(before: &[u8], after: &[u8], recalc_on_open: bool) -> R<(Vec<u8>, Value)> {
    let c = run(before, after)?;
    let mut w = Workbook::open(after.to_vec())?;
    w.options.recalc_on_open = recalc_on_open;
    let mut written = 0usize;
    let mut unchanged = 0usize;
    let mut cleared = 0usize;
    let mut refused = vec![];
    let mut spilled = vec![];
    for (k, o) in &c.cells {
        let sheet = &c.sheet_names[k.0];
        match &o.value {
            Some(v) if o.status != "refused" && o.spill_dims.is_some() => {
                // A new formula whose result spills: written as a dynamic-array formula.
                let (rows, cols) = o.spill_dims.unwrap();
                let mut vals = vec![v.clone()];
                vals.extend(o.spill.iter().map(|(_, x)| x.clone()));
                let at = format!("{}!{}", quote_sheet(sheet), k.1.to_a1());
                match w.set_spill(sheet, &k.1.to_a1(), rows, cols, &vals) {
                    Ok(()) => {
                        written += 1;
                        let last = CellRef { row: k.1.row + rows - 1, col: k.1.col + cols - 1 };
                        spilled.push(json!({"cell": at, "range": format!("{}:{}", k.1.to_a1(), last.to_a1())}));
                    }
                    Err(e) => {
                        // Not spilled: it stays a single-cell array formula showing the first value.
                        let _ = w.set_cached_value(sheet, &k.1.to_a1(), v.clone());
                        written += 1;
                        refused.push(json!({"cell": at, "reason": format!("not spilled: {e}")}));
                    }
                }
            }
            Some(v) if o.status != "refused" => {
                // The other cells of an array formula's range.
                for (at, sv) in &o.spill {
                    let cur = w.get_cell(sheet, &at.to_a1()).map(|c| c.value).unwrap_or(CellValue::Empty);
                    if !(same(sv, &cur) && cur != CellValue::Empty) {
                        let _ = w.set_cached_value(sheet, &at.to_a1(), sv.clone());
                    }
                }
                if same(v, &o.cached) && o.cached != CellValue::Empty {
                    unchanged += 1;
                    continue;
                }
                match w.set_cached_value(sheet, &k.1.to_a1(), v.clone()) {
                    Ok(()) => written += 1,
                    Err(_) => refused.push(json!({"cell": format!("{}!{}", quote_sheet(sheet), k.1.to_a1()), "reason": "array formula: left for Excel"})),
                }
            }
            _ => {
                // A stale saved value is dropped, so a reader that does not recalculate computes the
                // cell itself (or shows it empty) instead of showing a wrong number.
                if c.stale.contains(k) && w.set_cached_value(sheet, &k.1.to_a1(), CellValue::Empty).is_ok() {
                    cleared += 1;
                    let _ = clear_array_members(&mut w, sheet, k.1);
                }
                refused.push(json!({
                    "cell": format!("{}!{}", quote_sheet(sheet), k.1.to_a1()),
                    "reason": o.reason.clone().unwrap_or_default(),
                }))
            }
        }
    }
    let ranges = c.cells.values().any(|o| o.status != "refused" && !o.spill.is_empty());
    let bytes = if written > 0 || cleared > 0 || ranges { w.save()? } else { after.to_vec() };
    let n_ref = refused.len();
    refused.truncate(50);
    Ok((bytes, {
        let mut r = json!({"cached_values_written": written, "already_current": unchanged, "stale_values_cleared": cleared, "refused": refused, "refused_count": n_ref, "formulas": c.counts()});
        if !spilled.is_empty() {
            r["spilled"] = json!(spilled);
        }
        r
    }))
}

pub fn report_text(v: &Value) -> String {
    let mut s = String::new();
    for c in v["cells"].as_array().into_iter().flatten() {
        let val = match c["status"].as_str() {
            Some("refused") => format!("(not computed: {})", c["reason"].as_str().unwrap_or("")),
            _ => crate::util::brief_text15(&c["value"]),
        };
        let f = c["formula"].as_str().map(|f| format!(" {f} →")).unwrap_or_default();
        let st = match c["status"].as_str() {
            Some("verified") | Some("input") | Some("refused") | None => String::new(),
            Some(x) => format!(" [{x}]"),
        };
        let was = c.get("saved_value").map(|w| format!(" (was {})", crate::util::brief_text15(w))).unwrap_or_default();
        s.push_str(&format!("  {}:{f} {val}{was}{st}\n", c["cell"].as_str().unwrap_or("")));
    }
    s.push_str(&format!("formula cells: {}\n", counts_text(&v["formulas"])));
    s
}

pub fn counts_text(v: &Value) -> String {
    let parts: Vec<String> = v.as_object().into_iter().flatten().map(|(k, n)| format!("{n} {k}")).collect();
    let mut s = parts.join(", ");
    if s.is_empty() {
        s = "none".into();
    }
    s.push_str(" (verified = the evaluator reproduced Excel's saved value before the edit; computed = new formula; refused = no value reported)");
    s
}

/// Cells turned into values by [`formulas_to_values`]: `Sheet!A1` and the value as JSON.
pub type Converted = Vec<(String, Value)>;

/// `set --as-values`: every formula written between `before` and `after` is evaluated and replaced
/// by its result (a constant), like Excel's Paste Values. All or nothing: if any new formula cannot
/// be computed with confidence, nothing is converted and the reasons are returned as an error.
/// Returns the new bytes and the cells converted (`Sheet!A1`, value as JSON).
pub fn formulas_to_values(before: &[u8], after: &[u8]) -> R<(Vec<u8>, Converted)> {
    let mut wa = Workbook::open(before.to_vec())?;
    let c = run(before, after)?;
    let mut new_cells = vec![];
    for (k, o) in &c.cells {
        let sheet = &c.sheet_names[k.0];
        let old = wa.sheet_names().iter().any(|n| n == sheet).then(|| wa.get_cell(sheet, &k.1.to_a1()).ok()).flatten();
        if old.and_then(|x| x.formula).as_deref() == Some(o.formula.as_str()) {
            continue;
        }
        new_cells.push(k);
    }
    if new_cells.is_empty() {
        return err("--as-values: no new formula was written; give formulas (B2==UPPER(A2)) to turn into values");
    }
    let mut bad = vec![];
    for k in &new_cells {
        let o = &c.cells[*k];
        let at = format!("{}!{}", quote_sheet(&c.sheet_names[k.0]), k.1.to_a1());
        match (&o.value, o.status) {
            (_, "refused") => bad.push(format!("{at}: {}", o.reason.clone().unwrap_or_default())),
            (_, "volatile") => {
                bad.push(format!("{at}: volatile function (NOW/TODAY/RAND…): its value changes on every recalculation"))
            }
            (None, _) => bad.push(format!("{at}: no value")),
            _ => {}
        }
    }
    if !bad.is_empty() {
        let n = bad.len();
        bad.truncate(5);
        return err(format!(
            "--as-values: {n} formula(s) cannot be computed with confidence, nothing written: {}{}. Write them as formulas (without --as-values), or use functions the evaluator computes",
            bad.join("; "),
            if n > 5 { "; …" } else { "" }
        ));
    }
    let mut w = Workbook::open(after.to_vec())?;
    let mut done = vec![];
    for k in new_cells {
        let o = &c.cells[k];
        let sheet = &c.sheet_names[k.0];
        let v = o.value.clone().unwrap_or(CellValue::Empty);
        let shown = match &v {
            CellValue::Empty => Value::Null,
            CellValue::Number(x) if x.fract() == 0.0 && x.abs() < 1e15 => json!(*x as i64),
            CellValue::Number(x) => json!(x),
            CellValue::String(s) if s.is_empty() => Value::Null,
            CellValue::String(s) => json!(s),
            CellValue::Bool(b) => json!(b),
            CellValue::Error(e) => json!(e),
        };
        if v == CellValue::Empty || matches!(&v, CellValue::String(s) if s.is_empty()) {
            w.clear(sheet, &k.1.to_a1())?;
        } else {
            w.set_value(sheet, &k.1.to_a1(), v)?;
        }
        done.push((format!("{}!{}", quote_sheet(sheet), k.1.to_a1()), shown));
    }
    Ok((w.save()?, done))
}

/// Development check: every formula the array evaluator takes in `bytes`, judged by the same gate as
/// `calc`/`recalc` on the file as saved: `verified` (reproduced Excel's saved value), `disagrees`,
/// `declined` (not computable with confidence) or `input` (an input it reads could not be trusted).
#[doc(hidden)]
pub fn array_agreement(bytes: &[u8]) -> R<Value> {
    let mut w = Workbook::open(bytes.to_vec())?;
    let meta = Meta::load(&mut w)?;
    let mut fs = vec![];
    for s in w.sheets().to_vec() {
        if s.kind != SheetKind::Worksheet {
            continue;
        }
        for (at, c) in w.cells(&s.name)? {
            if let Some(f) = c.formula {
                fs.push(((s.name.clone(), at.row, at.col), f, c.value));
            }
        }
    }
    let own = own_cells(&mut w, &fs, &meta, &HashSet::new())?;
    if own.cells.is_empty() {
        return Ok(json!([]));
    }
    let c = run(bytes, bytes)?;
    let names = w.sheet_names();
    let own_keys: HashSet<(usize, CellRef)> = own
        .cells
        .iter()
        .map(|oc| (names.iter().position(|n| n == &oc.key.0).unwrap_or(0), CellRef { row: oc.key.1, col: oc.key.2 }))
        .collect();
    // Formula cells IronCalc got wrong (they disagree with Excel and are not the array evaluator's).
    let wrong_inputs: Vec<(usize, CellRef)> = c
        .cells
        .iter()
        .filter(|(k, o)| !own_keys.contains(k) && o.reason.as_deref().is_some_and(|r| r.contains("disagrees")))
        .map(|(k, _)| *k)
        .collect();
    let mut out = vec![];
    for oc in &own.cells {
        let si = names.iter().position(|n| n == &oc.key.0).unwrap_or(0);
        let at = CellRef { row: oc.key.1, col: oc.key.2 };
        let Some(o) = c.cells.get(&(si, at)) else { continue };
        let r = o.reason.clone().unwrap_or_default();
        let verdict = match o.status {
            "verified" => "verified",
            "computed" => "no_saved_value",
            _ if r.contains("disagrees") => {
                let reads_wrong = precedents(&o.formula, si, &names, &meta, 0).iter().any(|p| match p {
                    Prec::Area(psi, rg) => wrong_inputs.iter().any(|(wsi, wc)| wsi == psi && rg.contains(*wc)),
                    Prec::Dynamic => false,
                });
                if reads_wrong {
                    "input"
                } else {
                    "disagrees"
                }
            }
            _ if r.starts_with("array formula xle cannot") => "declined",
            _ => "input",
        };
        out.push(json!({
            "cell": format!("{}!{}", quote_sheet(&oc.key.0), at.to_a1()),
            "formula": oc.formula,
            "excel": value_json(&o.cached, None, &meta),
            "verdict": verdict,
            "reason": o.reason,
        }));
    }
    Ok(Value::Array(out))
}

#[cfg(test)]
mod tests {
    use super::array_style;
    fn arr(f: &str) -> bool {
        array_style(f, &|n: &str| n == "Data").is_some()
    }
    #[test]
    fn array_style_detection() {
        for f in [
            "LOOKUP(2,1/($B$3:B6=B7),$D$3:D6)",
            "SUM((A1:A5=\"a\")*B1:B5)",
            "MAX(IF(A1:A5=\"a\",B1:B5))",
            "SUM(--A1:A5)",
            "INDEX(B:B,MATCH(1,(A:A=1)*(C:C=2),0))",
            "SUM(COUNTIF(A1:A5,{\"a\",\"b\"}))",
            "SUM(Data*2)",
            "SUMPRODUCT(MAX((A1:A5=1)*B1:B5))",
            "Sheet2!A1:A5&\"x\"",
            "SUM(Sales[Amount]*2)",
            "SUMPRODUCT(SUMIFS(Data!$C:$C,Data!$A:$A,$C$2,Data!$B:$B,$C$11:$C$13))",
            "SUMPRODUCT(COUNTIFS(B:B,C11:C13))",
            "SUMPRODUCT(SUMIF(B:B,C11:C13,C:C))",
            "SUMPRODUCT(COUNTIF(A1:A5,{\"a\",\"b\"}))",
            "COUNTIF(A1:A5,Data)",
            "SUMPRODUCT(--(MOD($B$2:$B$100,1)>=$H6))",
            "SUMPRODUCT(--ISNUMBER(SEARCH(L2,C3:G3)))",
            "SUMPRODUCT(LEN(A1:A9))",
            "ISNUMBER(A1:A5)",
        ] {
            assert!(arr(f), "{f}");
        }
        for f in [
            "SUMPRODUCT((A1:A5=\"a\")*B1:B5)",
            "SUMPRODUCT(--(A1:A5=\"a\"),B1:B5)",
            "SUM(B1:B5)*2",
            "SUM((B1:B5))+1",
            "COUNTIF(A1:A5,\"<>\"&A1)",
            "VLOOKUP(\"x*y\",A1:B5,2,FALSE)",
            "A1*B1+C1",
            "SUM(A1:A5 B2:B9)",
            "INDEX(A1:A5,2)*2",
            "SUMIFS(B:B,A:A,\">=\"&D1)",
            "SUMIFS(C:C,A:A,D1,B:B,\"x\")",
            "COUNTIFS(A:A,D1,B:B,E1)",
            "SUMIF(A1:A9,D1,B1:B9)",
            "COUNTIF(A:A,MAX(B1:B2))",
            "ISNUMBER(MATCH(D1,A1:A9,0))",
            "IFERROR(INDEX(B1:B9,MATCH(D1,A1:A9,0)),\"\")",
            "WORKDAY(A1,5,H1:H9)",
            "ROUND(SUM(A1:A9),2)",
            "TEXTJOIN(\",\",TRUE,A1:A9)",
            "LEN(A1)+MOD(B1,2)",
            "SUMIFS(C:C,A:A,INDEX(D1:D9,2))",
            "\"A1:A5=1\"",
            "[@Qty]*[@Price]",
            "Rate*2",
        ] {
            assert!(!arr(f), "{f}");
        }
    }
}
