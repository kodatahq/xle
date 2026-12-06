//! xle's array evaluator: Excel's array-formula semantics (Ctrl+Shift+Enter and dynamic arrays) for the
//! formulas the main evaluator (IronCalc) is not trusted on.
//!
//! IronCalc computes the workbook; this layer then evaluates the array-style formulas itself, reading
//! every input from IronCalc's results, and feeds its own results back so that dependants are
//! recomputed (see `calc.rs`). It is deliberately narrow: a formula is computed only if every function
//! it uses is implemented here and nothing in its evaluation depends on behaviour this layer does not
//! model (locale date parsing, text collation beyond plain letters and digits, approximate lookups on
//! unsorted data, …). Otherwise the result is "unknown" and the cell is refused, never guessed.

mod funcs;
mod parse;
mod text;
mod value;

pub use parse::{parse, Node, Op, ERRORS, MAX_COL, MAX_ROW};
pub use value::{Area, Arr, S, UNKNOWN, V};

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use value::{num, num_text, text_num};

/// Largest array materialized (cells); beyond it the formula is not computed.
const MAX_CELLS: usize = 4_000_000;
/// Largest array computed on, counting rows of a whole-column reference: one full column. Excel's
/// results on bigger arrays (several whole columns in arithmetic) are not modelled.
const LARGEST_ARRAY: usize = 1_048_576;

/// What the evaluator reads from the workbook.
pub trait Ctx {
    fn sheet_index(&self, name: &str) -> Option<usize>;
    /// Value of a cell (formula cells: their computed value).
    fn value(&self, sheet: usize, row: u32, col: u32) -> S;
    /// Last used row and column of a sheet (cells past it are empty).
    fn extent(&self, sheet: usize) -> (u32, u32);
    /// A defined name's formula (without `=`), resolved for a formula on `sheet`.
    fn name(&self, name: &str, sheet: usize) -> Option<String>;
    /// Is the row hidden (None: unknown).
    fn row_hidden(&self, sheet: usize, row: u32) -> Option<bool>;
    /// Does the cell hold a SUBTOTAL or AGGREGATE formula.
    fn is_subtotal(&self, sheet: usize, row: u32, col: u32) -> bool;
    fn date1904(&self) -> bool;
}

/// How the formula is stored, which decides how its result fills cells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// A legacy array formula (`t="array"`) over `rows`×`cols` cells.
    Cse { rows: u32, cols: u32 },
    /// A dynamic-array formula: the whole result, which spills.
    Dynamic,
}

/// Result of evaluating one formula.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<S>,
}

/// Evaluate `f` (file form, no `=`) as an array formula entered on `sheet` at (`row`, `col`).
/// `Err` = cannot be computed with confidence (reason).
pub fn eval_formula(f: &str, sheet: usize, row: u32, col: u32, mode: Mode, ctx: &dyn Ctx) -> Result<Grid, String> {
    let node = parse(f)?;
    let ev = Ev { ctx, sheet, at: (row, col), cache: RefCell::new(HashMap::new()), depth: RefCell::new(0) };
    let v = ev.eval(&node)?;
    let a = ev.arr(&v)?;
    let (rows, cols) = match mode {
        Mode::Cse { rows, cols } => (rows as usize, cols as usize),
        Mode::Dynamic => (a.rows, a.cols),
    };
    if rows * cols > 1_000_000 {
        return Err("the result is too large".into());
    }
    let mut data = Vec::with_capacity(rows * cols);
    for r in 0..rows {
        for c in 0..cols {
            // A legacy array range larger than the result: a 1-row/1-column result repeats, the rest is #N/A.
            let rr = if a.rows == 1 { 0 } else { r };
            let cc = if a.cols == 1 { 0 } else { c };
            let s = if rr < a.rows && cc < a.cols { a.get(rr, cc).clone() } else { S::Err("#N/A") };
            let s = match s {
                S::Empty => S::Num(0.0),
                S::Err(e) if e == UNKNOWN => {
                    return Err("part of the result depends on behaviour xle's array evaluator does not model".into())
                }
                x => x,
            };
            data.push(s);
        }
    }
    Ok(Grid { rows, cols, data })
}

pub(crate) type R<T> = Result<T, String>;

pub(crate) struct Ev<'a> {
    pub ctx: &'a dyn Ctx,
    pub sheet: usize,
    pub at: (u32, u32),
    cache: RefCell<HashMap<Area, Rc<Arr>>>,
    depth: RefCell<u32>,
}

impl<'a> Ev<'a> {
    pub fn eval(&self, n: &Node) -> R<V> {
        Ok(match n {
            Node::Num(x) => V::S(S::Num(*x)),
            Node::Text(t) => V::S(S::Text(t.clone())),
            Node::Bool(b) => V::S(S::Bool(*b)),
            Node::Err(e) => V::S(S::Err(e)),
            Node::Missing => V::S(S::Empty),
            Node::Ref { sheet, r1, c1, r2, c2 } => {
                let si = match sheet {
                    Some(s) => match self.ctx.sheet_index(s) {
                        Some(i) => i,
                        None => return Ok(V::err("#REF!")),
                    },
                    None => self.sheet,
                };
                V::R(Area { sheet: si, r1: *r1, c1: *c1, r2: *r2, c2: *c2 })
            }
            Node::Name(name) => {
                let Some(def) = self.ctx.name(name, self.sheet) else { return Ok(V::err("#NAME?")) };
                {
                    let mut d = self.depth.borrow_mut();
                    if *d > 8 {
                        return Err("defined names nest too deeply".into());
                    }
                    *d += 1;
                }
                let r = parse(&def).and_then(|n| self.eval(&n));
                *self.depth.borrow_mut() -= 1;
                r?
            }
            Node::Neg(x) => {
                let v = self.eval(x)?;
                self.map1(&v, &mut |s| match to_num(s) {
                    Ok(n) => num(-n),
                    Err(e) => e,
                })?
            }
            Node::Pct(x) => {
                let v = self.eval(x)?;
                self.map1(&v, &mut |s| match to_num(s) {
                    Ok(n) => num(n / 100.0),
                    Err(e) => e,
                })?
            }
            Node::Bin(op, a, b) => {
                let a = self.eval(a)?;
                let b = self.eval(b)?;
                let op = *op;
                self.map_n(&[a, b], &mut |x| binary(op, &x[0], &x[1]))?
            }
            Node::Range(a, b) => {
                let (a, b) = (self.eval(a)?, self.eval(b)?);
                match (a, b) {
                    (V::R(x), V::R(y)) if x.sheet == y.sheet => V::R(Area {
                        sheet: x.sheet,
                        r1: x.r1.min(y.r1),
                        c1: x.c1.min(y.c1),
                        r2: x.r2.max(y.r2),
                        c2: x.c2.max(y.c2),
                    }),
                    (V::S(S::Err(e)), _) | (_, V::S(S::Err(e))) => V::err(e),
                    _ => V::err("#VALUE!"),
                }
            }
            Node::Array(rows) => {
                let r = rows.len();
                let c = rows[0].len();
                let mut data = Vec::with_capacity(r * c);
                for row in rows {
                    for x in row {
                        data.push(match self.eval(x)? {
                            V::S(s) => s,
                            _ => return Err("bad array constant".into()),
                        });
                    }
                }
                V::A(Rc::new(Arr::new(r, c, data)))
            }
            Node::Func(name, args) => funcs::call(self, name, args)?,
        })
    }

    /// Materialize a reference (cached for the evaluation).
    pub fn area(&self, a: &Area) -> R<Rc<Arr>> {
        if let Some(x) = self.cache.borrow().get(a) {
            return Ok(x.clone());
        }
        let (last_r, last_c) = self.ctx.extent(a.sheet);
        let rows = a.rows();
        let cols = a.cols();
        let stored = (last_r.saturating_sub(a.r1) + 1).min(a.r2 - a.r1 + 1) as usize;
        let stored = if last_r < a.r1 { 0 } else { stored };
        if stored * cols > MAX_CELLS {
            return Err("a referenced range is too large".into());
        }
        let mut data = Vec::with_capacity(stored * cols);
        for r in 0..stored as u32 {
            for c in 0..cols as u32 {
                let col = a.c1 + c;
                data.push(if col > last_c { S::Empty } else { self.ctx.value(a.sheet, a.r1 + r, col) });
            }
        }
        let arr = Rc::new(Arr { rows, cols, data, stored, tail: vec![S::Empty; cols] });
        self.cache.borrow_mut().insert(*a, arr.clone());
        Ok(arr)
    }

    pub fn arr(&self, v: &V) -> R<Rc<Arr>> {
        Ok(match v {
            V::S(s) => Rc::new(Arr::scalar(s.clone())),
            V::A(a) => a.clone(),
            V::R(a) => self.area(a)?,
        })
    }

    /// The single value of a scalar argument (a one-cell reference is read; a multi-cell value is not
    /// scalar: callers lift instead).
    pub fn scalar(&self, v: &V) -> R<Option<S>> {
        Ok(match v {
            V::S(s) => Some(s.clone()),
            V::R(a) if a.single() => Some(self.ctx.value(a.sheet, a.r1, a.c1)),
            _ => None,
        })
    }

    pub fn is_multi(v: &V) -> bool {
        match v {
            V::S(_) => false,
            V::R(a) => !a.single(),
            V::A(_) => true,
        }
    }

    pub fn map1(&self, v: &V, f: &mut dyn FnMut(&S) -> S) -> R<V> {
        if let Some(s) = self.scalar(v)? {
            return Ok(V::S(f(&s)));
        }
        let a = self.arr(v)?;
        Ok(V::A(Rc::new(a.map(f))))
    }

    /// Apply a scalar function element by element over broadcast arguments (Excel's lifting).
    pub fn map_n(&self, args: &[V], f: &mut dyn FnMut(&[S]) -> S) -> R<V> {
        let mut scal = Vec::with_capacity(args.len());
        let mut all_scalar = true;
        for a in args {
            match self.scalar(a)? {
                Some(s) => scal.push(Some(s)),
                None => {
                    all_scalar = false;
                    scal.push(None)
                }
            }
        }
        if all_scalar {
            let xs: Vec<S> = scal.into_iter().map(|x| x.unwrap()).collect();
            return Ok(V::S(f(&xs)));
        }
        let arrs: Vec<Option<Rc<Arr>>> = args
            .iter()
            .zip(&scal)
            .map(|(a, s)| if s.is_some() { Ok(None) } else { self.arr(a).map(Some) })
            .collect::<R<_>>()?;
        let rows = arrs.iter().flatten().map(|a| a.rows).max().unwrap_or(1);
        let cols = arrs.iter().flatten().map(|a| a.cols).max().unwrap_or(1);
        // Rows that differ: below the stored part of every multi-row argument all rows are alike.
        let mismatch = arrs.iter().flatten().any(|a| a.rows > 1 && a.rows < rows);
        let stored = if mismatch {
            rows
        } else {
            arrs.iter().flatten().filter(|a| a.rows > 1).map(|a| a.stored).max().unwrap_or(rows).min(rows)
        };
        if stored * cols > MAX_CELLS || rows * cols > LARGEST_ARRAY {
            return Err("an intermediate array is too large".into());
        }
        let mut xs: Vec<S> = vec![S::Empty; args.len()];
        let at = |r: usize, c: usize, xs: &mut Vec<S>| {
            for (i, a) in arrs.iter().enumerate() {
                xs[i] = match a {
                    None => scal[i].clone().unwrap(),
                    Some(a) => {
                        let rr = if a.rows == 1 { 0 } else { r };
                        let cc = if a.cols == 1 { 0 } else { c };
                        if rr < a.rows && cc < a.cols {
                            a.get(rr, cc).clone()
                        } else {
                            S::Err("#N/A")
                        }
                    }
                };
            }
        };
        let mut data = Vec::with_capacity(stored * cols);
        for r in 0..stored {
            for c in 0..cols {
                at(r, c, &mut xs);
                data.push(f(&xs));
            }
        }
        let mut tail = vec![];
        if stored < rows {
            for c in 0..cols {
                at(stored, c, &mut xs);
                tail.push(f(&xs));
            }
        }
        Ok(V::A(Rc::new(Arr { rows, cols, data, stored, tail })))
    }
}

/// Number from a scalar as arithmetic coerces it.
pub fn to_num(s: &S) -> Result<f64, S> {
    match s {
        S::Num(n) => Ok(*n),
        S::Empty => Ok(0.0),
        S::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        S::Text(t) => text_num(t).map_err(|unknown| if unknown { S::unknown() } else { S::Err("#VALUE!") }),
        S::Err(e) => Err(S::Err(e)),
    }
}

/// Text from a scalar as `&` coerces it.
pub fn to_text(s: &S) -> Result<String, S> {
    match s {
        S::Text(t) => Ok(t.clone()),
        S::Empty => Ok(String::new()),
        S::Bool(b) => Ok(if *b { "TRUE" } else { "FALSE" }.into()),
        S::Num(n) => num_text(*n).ok_or(S::unknown()),
        S::Err(e) => Err(S::Err(e)),
    }
}

/// Truth value of a condition (IF, FILTER include, AND/OR on scalars).
pub fn to_bool(s: &S) -> Result<bool, S> {
    match s {
        S::Bool(b) => Ok(*b),
        S::Num(n) => Ok(*n != 0.0),
        S::Empty => Ok(false),
        S::Text(t) if t.eq_ignore_ascii_case("TRUE") => Ok(true),
        S::Text(t) if t.eq_ignore_ascii_case("FALSE") => Ok(false),
        S::Text(_) => Err(S::Err("#VALUE!")),
        S::Err(e) => Err(S::Err(e)),
    }
}

/// Text Excel would order the same way as a plain case-insensitive comparison: letters, digits and
/// spaces only. Anything else (punctuation, accents) follows Excel's collation, which is not modelled.
pub fn plain_text(t: &str) -> bool {
    t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ')
}

/// Compare two scalars as Excel's comparison operators do. `None` = unknown order.
pub fn compare(a: &S, b: &S) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering::*;
    let rank = |s: &S| match s {
        S::Num(_) => 0,
        S::Text(_) => 1,
        S::Bool(_) => 2,
        _ => 3,
    };
    let (a, b) = match (a, b) {
        (S::Empty, S::Empty) => return Some(Equal),
        (S::Empty, S::Num(_)) => (S::Num(0.0), b.clone()),
        (S::Num(_), S::Empty) => (a.clone(), S::Num(0.0)),
        (S::Empty, S::Text(_)) => (S::Text(String::new()), b.clone()),
        (S::Text(_), S::Empty) => (a.clone(), S::Text(String::new())),
        (S::Empty, S::Bool(_)) => (S::Bool(false), b.clone()),
        (S::Bool(_), S::Empty) => (a.clone(), S::Bool(false)),
        _ => (a.clone(), b.clone()),
    };
    match (&a, &b) {
        (S::Num(x), S::Num(y)) => x.partial_cmp(y),
        (S::Bool(x), S::Bool(y)) => Some(x.cmp(y)),
        (S::Text(x), S::Text(y)) => {
            let (lx, ly) = (x.to_lowercase(), y.to_lowercase());
            if lx == ly {
                return Some(Equal);
            }
            if plain_text(x) && plain_text(y) {
                Some(lx.cmp(&ly))
            } else {
                None
            }
        }
        _ => Some(rank(&a).cmp(&rank(&b))),
    }
}

/// Case-insensitive equality as `=` does it.
pub fn equal(a: &S, b: &S) -> bool {
    match (a, b) {
        (S::Text(x), S::Text(y)) => x == y || x.to_lowercase() == y.to_lowercase(),
        _ => compare(a, b) == Some(std::cmp::Ordering::Equal),
    }
}

fn binary(op: Op, a: &S, b: &S) -> S {
    if let S::Err(e) = a {
        return S::Err(e);
    }
    if let S::Err(e) = b {
        return S::Err(e);
    }
    match op {
        Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow => {
            let x = match to_num(a) {
                Ok(x) => x,
                Err(e) => return e,
            };
            let y = match to_num(b) {
                Ok(y) => y,
                Err(e) => return e,
            };
            match op {
                Op::Add => num(x + y),
                Op::Sub => num(x - y),
                Op::Mul => num(x * y),
                Op::Div => {
                    if y == 0.0 {
                        S::Err("#DIV/0!")
                    } else {
                        num(x / y)
                    }
                }
                _ => {
                    if x == 0.0 && y == 0.0 {
                        S::Err("#NUM!")
                    } else if x == 0.0 && y < 0.0 {
                        S::Err("#DIV/0!")
                    } else {
                        num(x.powf(y))
                    }
                }
            }
        }
        Op::Cat => match (to_text(a), to_text(b)) {
            (Ok(x), Ok(y)) => S::Text(x + &y),
            (Err(e), _) | (_, Err(e)) => e,
        },
        Op::Eq => S::Bool(equal(a, b)),
        Op::Ne => S::Bool(!equal(a, b)),
        _ => {
            use std::cmp::Ordering::*;
            let Some(o) = compare(a, b) else { return S::unknown() };
            S::Bool(match op {
                Op::Lt => o == Less,
                Op::Le => o != Greater,
                Op::Gt => o == Greater,
                _ => o != Less,
            })
        }
    }
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Excel serial date → (y, m, d) in the 1900 system (with its 1900-02-29).
pub fn ymd(serial: f64) -> Option<(i32, u32, u32)> {
    if !(0.0..2958466.0).contains(&serial) {
        return None;
    }
    let n = serial.floor() as i64;
    match n {
        0 => Some((1900, 1, 0)),
        60 => Some((1900, 2, 29)),
        _ => {
            let days = if n < 60 { n - 25568 } else { n - 25569 };
            let (y, m, d) = civil_from_days(days);
            Some((y as i32, m, d))
        }
    }
}

/// (y, m, d) → serial (1900 system); month and day may overflow as in DATE.
pub fn serial(y: i64, m: i64, d: i64) -> Option<f64> {
    let y = if (0..1900).contains(&y) { y + 1900 } else { y };
    if !(1900..=9999).contains(&y) {
        return None;
    }
    let total_m = y * 12 + (m - 1);
    let (yy, mm) = (total_m.div_euclid(12), total_m.rem_euclid(12) + 1);
    let days = days_from_civil(yy, mm, 1) + d - 1;
    let mut n = days + 25569;
    if n < 61 {
        n -= 1; // before the fictitious 1900-02-29
        if n >= 60 {
            n += 1;
        }
    }
    let s = n as f64;
    if !(0.0..2958466.0).contains(&s) {
        return None;
    }
    Some(s)
}

#[cfg(test)]
mod tests;
