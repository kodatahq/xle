//! `audit`: a read-only linter for spreadsheet models. It lists formula patterns
//! that are often bugs (double counting, typed-in numbers among formulas, a
//! formula unlike its neighbours, a range that stops short, approximate lookups,
//! text used in arithmetic, broken colour coding, …). A finding is a place to
//! look, not proof of a bug.
//!
//! `since`: report only findings that are new compared with an earlier version
//! of the file. Every write command runs this on the cells it wrote, so an agent
//! sees "your new formula differs from its neighbours" without asking.

use crate::util::{quote_sheet, R};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use xle_core::refs::{self, Area, AreaKind, Tok};
use xle_core::{Cell, CellRef, CellValue, Range, SheetKind, Workbook};

/// Rules, most serious first: (id, what it means).
pub const RULES: &[(&str, &str)] = &[
    ("error", "the formula's saved result is an error, or it contains #REF!"),
    ("double-count", "a value is added on top of a SUM that already includes it"),
    ("self-reference", "the formula reads its own cell (circular)"),
    ("no-references", "a formula with no cell references: a typed-in result"),
    ("number-among-formulas", "a typed number between formulas that agree with each other"),
    ("inconsistent", "the formula differs from the formulas on both sides, which agree with each other (checks of written cells, and --all)"),
    ("range-stops-short", "an aggregate's range stops before numbers that sit between it and the formula"),
    ("text-in-arithmetic", "a cell holding text is used in arithmetic"),
    ("approximate-match", "MATCH/VLOOKUP/HLOOKUP in approximate mode: right only on sorted data"),
    ("pasted-constant", "a long constant inside a formula (looks like a pasted result)"),
    ("typed-assumption", "a number typed into a formula that is also an input cell's value: reference the cell"),
    ("unlike-row", "a written formula unlike the next two formulas in its row, which agree (write checks only)"),
    ("link-label", "a direct link whose row label shares no word with the source row's label (--all only)"),
    ("link-period", "a link to another sheet whose column header (year/period) differs"),
    ("colour-coding", "the font colour breaks the sheet's link colour (links to other sheets in their own colour)"),
    ("empty-reference", "a formula reads an empty cell inside a filled row or column: a value is missing, or the reference is off"),
    ("sign-convention", "a deduction row is positive although the sheet's note asks for deductions as negative numbers"),
    ("label-sign", "the signs disagree with a label that spells out a subtraction (\"NOPAT (EBIT - Tax)\")"),
];

#[derive(Clone, Debug)]
pub struct Finding {
    pub rule: &'static str,
    pub sheet: usize,
    pub at: CellRef,
    pub message: String,
    /// Grouping key: neighbouring cells with the same rule and key are merged.
    pub key: String,
}

struct SheetCells {
    name: String,
    cells: HashMap<CellRef, Cell>,
}

impl SheetCells {
    fn get(&self, r: u32, c: u32) -> Option<&Cell> {
        if r == 0 || c == 0 {
            return None;
        }
        self.cells.get(&CellRef { row: r, col: c })
    }
}

fn is_num(c: Option<&Cell>) -> bool {
    matches!(c.map(|c| &c.value), Some(CellValue::Number(_)))
}

fn text_of(c: Option<&Cell>) -> Option<&str> {
    match c.map(|c| &c.value) {
        Some(CellValue::String(s)) if !s.trim().is_empty() => Some(s.as_str()),
        _ => None,
    }
}

/// R1C1-style shape of a formula: references written relative to the cell, so
/// formulas filled across or down have the same shape.
pub fn shape(f: &str, at: CellRef) -> String {
    let rc = |abs: bool, v: u32, base: u32, p: char| -> String {
        if abs {
            format!("{p}{v}")
        } else {
            format!("{p}[{}]", v as i64 - base as i64)
        }
    };
    refs::rewrite_refs(f, |t| {
        let a = &t.area;
        Some(match a.kind {
            AreaKind::Cell => format!("{}{}", rc(a.abs_r1, a.r1, at.row, 'R'), rc(a.abs_c1, a.c1, at.col, 'C')),
            AreaKind::Range => format!(
                "{}{}:{}{}",
                rc(a.abs_r1, a.r1, at.row, 'R'),
                rc(a.abs_c1, a.c1, at.col, 'C'),
                rc(a.abs_r2, a.r2, at.row, 'R'),
                rc(a.abs_c2, a.c2, at.col, 'C')
            ),
            AreaKind::Cols => format!("{}:{}", rc(a.abs_c1, a.c1, at.col, 'C'), rc(a.abs_c2, a.c2, at.col, 'C')),
            AreaKind::Rows => format!("{}:{}", rc(a.abs_r1, a.r1, at.row, 'R'), rc(a.abs_r2, a.r2, at.row, 'R')),
        })
    })
    .replace(' ', "")
    .to_ascii_uppercase()
}

/// Skip a quoted string starting at `i` (either quote kind); returns the index after it.
fn skip_quote(b: &[u8], i: usize) -> usize {
    let q = b[i];
    let mut j = i + 1;
    while j < b.len() {
        if b[j] == q {
            if b.get(j + 1) == Some(&q) {
                j += 2;
                continue;
            }
            return j + 1;
        }
        j += 1;
    }
    b.len()
}

/// Arguments of the call whose `(` is at `open`: byte spans (trimmed) and the index of the `)`.
fn call_args(f: &str, open: usize) -> (Vec<(usize, usize)>, usize) {
    let b = f.as_bytes();
    let mut depth = 0i32;
    let mut args = vec![];
    let mut start = open + 1;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                i = skip_quote(b, i);
                continue;
            }
            b'(' | b'{' => depth += 1,
            b')' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    args.push((start, i));
                    break;
                }
            }
            b',' if depth == 1 => {
                args.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let trim = |(s, e): (usize, usize)| {
        let t = &f[s..e];
        let s2 = s + (t.len() - t.trim_start().len());
        let e2 = e - (t.len() - t.trim_end().len());
        (s2, e2.max(s2))
    };
    let close = i.min(b.len());
    if args.len() == 1 && f[args[0].0..args[0].1].trim().is_empty() {
        return (vec![], close);
    }
    (args.into_iter().map(trim).collect(), close)
}

struct Call {
    name: String,
    /// Span from the name to the closing parenthesis.
    span: (usize, usize),
    args: Vec<(usize, usize)>,
}

fn calls(f: &str, toks: &[Tok]) -> Vec<Call> {
    let b = f.as_bytes();
    let mut out = vec![];
    for t in toks {
        if let Tok::Func { start, end, name } = t {
            let mut open = *end;
            while open < b.len() && b[open] != b'(' {
                open += 1;
            }
            if open >= b.len() {
                continue;
            }
            let (args, close) = call_args(f, open);
            let n = name.trim_start_matches("_XLFN.").trim_start_matches("_XLWS.").to_string();
            out.push(Call { name: n, span: (*start, close), args });
        }
    }
    out
}

/// Numeric literals outside strings and references.
fn literals(f: &str, toks: &[Tok]) -> Vec<String> {
    let b = f.as_bytes();
    let mut skip: Vec<(usize, usize)> = toks
        .iter()
        .map(|t| match t {
            Tok::Ref(r) => (r.start, r.end),
            Tok::Struct(s) => (s.start, s.end),
            Tok::Func { start, end, .. } | Tok::Name { start, end, .. } => (*start, *end),
        })
        .collect();
    skip.sort();
    let mut out = vec![];
    let mut i = 0;
    let mut k = 0;
    while i < b.len() {
        while k < skip.len() && skip[k].1 <= i {
            k += 1;
        }
        if k < skip.len() && skip[k].0 <= i {
            i = skip[k].1;
            continue;
        }
        if b[i] == b'"' {
            i = skip_quote(b, i);
            continue;
        }
        if b[i].is_ascii_digit() || (b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let prev_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'$');
            let s = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            if i < b.len()
                && (b[i] == b'E' || b[i] == b'e')
                && b.get(i + 1).is_some_and(|c| c.is_ascii_digit() || *c == b'-' || *c == b'+')
            {
                i += 2;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if prev_ok {
                out.push(f[s..i].to_string());
            }
            continue;
        }
        i += 1;
    }
    out
}

fn significant_digits(lit: &str) -> usize {
    let m = lit.split(['E', 'e']).next().unwrap_or(lit);
    let digits: String = m.chars().filter(char::is_ascii_digit).collect();
    let t = digits.trim_start_matches('0');
    let t = if m.contains('.') { t } else { t.trim_end_matches('0') };
    t.len()
}

/// Parenthesis depth at byte `i` (strings skipped).
fn depth_at(b: &[u8], i: usize) -> i32 {
    let mut d = 0;
    let mut j = 0;
    while j < i.min(b.len()) {
        match b[j] {
            b'"' => {
                j = skip_quote(b, j);
                continue;
            }
            b'(' => d += 1,
            b')' => d -= 1,
            _ => {}
        }
        j += 1;
    }
    d
}

fn prev_char(b: &[u8], mut i: usize) -> Option<u8> {
    while i > 0 {
        i -= 1;
        if b[i] != b' ' {
            return Some(b[i]);
        }
    }
    None
}

fn next_char(b: &[u8], mut i: usize) -> Option<u8> {
    while i < b.len() {
        if b[i] != b' ' {
            return Some(b[i]);
        }
        i += 1;
    }
    None
}

const AGGREGATES: &[&str] = &["SUM", "AVERAGE", "MIN", "MAX", "COUNT", "COUNTA", "PRODUCT", "MEDIAN", "AVERAGEA"];
const NO_ARG_OK: &[&str] = &["NOW", "TODAY", "RAND", "RANDBETWEEN", "NA", "PI", "ROW", "COLUMN", "TRUE", "FALSE"];
const STOP: &[&str] = &[
    "the",
    "and",
    "for",
    "from",
    "total",
    "less",
    "add",
    "net",
    "plus",
    "minus",
    "with",
    "per",
    "end",
    "beginning",
    "ending",
    "year",
    "period",
    "value",
    "amount",
    "of",
    "in",
    "to",
];

fn words(s: &str) -> HashSet<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .map(|w| w.to_lowercase())
        .filter(|w| w.len() >= 3 && !STOP.contains(&w.as_str()) && !w.chars().all(|c| c.is_ascii_digit()))
        .map(|w| w.trim_end_matches('s').to_string())
        .collect()
}

/// Row label: the nearest text cell to the left in the same row.
fn row_label(s: &SheetCells, at: CellRef) -> Option<String> {
    let mut c = at.col;
    while c > 1 {
        c -= 1;
        if let Some(t) = text_of(s.get(at.row, c)) {
            if t.chars().filter(|ch| ch.is_alphabetic()).count() >= 3 {
                return Some(t.trim().to_string());
            }
        }
    }
    None
}

/// Period header: the nearest cell above in the same column that names a year
/// (a number 1990-2100 or text containing one, like "FY2024" or "2024E").
fn period_header(s: &SheetCells, at: CellRef) -> Option<u32> {
    let year_in = |t: &str| -> Option<u32> {
        let d: Vec<char> = t.chars().collect();
        for w in d.windows(4).enumerate() {
            let (i, w) = w;
            if w.iter().all(char::is_ascii_digit)
                && (i == 0 || !d[i - 1].is_ascii_digit())
                && d.get(i + 4).is_none_or(|c| !c.is_ascii_digit())
            {
                let y: u32 = w.iter().collect::<String>().parse().ok()?;
                if (1990..=2100).contains(&y) {
                    return Some(y);
                }
            }
        }
        None
    };
    let year_of = |c: Option<&Cell>| -> Option<u32> {
        match c.map(|c| &c.value) {
            Some(CellValue::Number(n)) if n.fract() == 0.0 && (1990.0..=2100.0).contains(n) => Some(*n as u32),
            Some(CellValue::String(t)) => year_in(t),
            _ => None,
        }
    };
    let mut r = at.row;
    while r > 1 && at.row - r < 200 {
        r -= 1;
        if let Some(y) = year_of(s.get(r, at.col)) {
            // a header row: at least three cells in the row name years
            let lo = at.col.saturating_sub(6).max(1);
            let n = (lo..at.col + 7).filter(|c| year_of(s.get(r, *c)).is_some()).count();
            if n >= 3 {
                return Some(y);
            }
        }
    }
    None
}

fn same_sheet(t_sheet: &Option<String>, own: &str) -> bool {
    match t_sheet {
        None => true,
        Some(s) => s.eq_ignore_ascii_case(own),
    }
}

fn area_text(a: &Area) -> String {
    let mut x = *a;
    x.abs_c1 = false;
    x.abs_c2 = false;
    x.abs_r1 = false;
    x.abs_r2 = false;
    x.to_text()
}

/// Values of formulas: cached in the file, or evaluated for formulas that have none.
pub type Values = HashMap<(String, CellRef), CellValue>;

/// Load the worksheets to audit (all, or those named in `only`). Formula cells with
/// no cached value take their value from `values` when given.
fn load(w: &mut Workbook, only: Option<&HashSet<String>>, values: Option<&Values>) -> R<Vec<Option<SheetCells>>> {
    let mut out = vec![];
    for s in w.sheets().to_vec() {
        if s.kind != SheetKind::Worksheet || only.is_some_and(|o| !o.contains(&s.name)) {
            out.push(None);
            continue;
        }
        let mut cells: HashMap<CellRef, Cell> = w.cells(&s.name)?.into_iter().collect();
        if let Some(vals) = values {
            for (at, c) in cells.iter_mut() {
                if c.formula.is_some() && c.value == CellValue::Empty {
                    if let Some(v) = vals.get(&(s.name.clone(), *at)) {
                        c.value = v.clone();
                    }
                }
            }
        }
        out.push(Some(SheetCells { name: s.name.clone(), cells }));
    }
    Ok(out)
}

/// Evaluate the formulas that have no cached value (new formulas written by a tool that
/// does not calculate), so value-based rules see them. Files over `max_bytes` are skipped.
pub fn missing_values(bytes: &[u8], only: Option<&HashSet<String>>, max_bytes: usize) -> Values {
    if bytes.len() > max_bytes {
        return Values::new();
    }
    let Ok(mut w) = Workbook::open(bytes.to_vec()) else { return Values::new() };
    let mut keys = vec![];
    for s in w.sheets().to_vec() {
        if s.kind != SheetKind::Worksheet || only.is_some_and(|o| !o.contains(&s.name)) {
            continue;
        }
        let Ok(cells) = w.cells(&s.name) else { continue };
        // only sheets where a value-based rule can fire: a sign note, or a label that subtracts
        let relevant = cells.iter().any(|(_, c)| match &c.value {
            CellValue::String(t) => {
                crate::conventions::negative_note(t) || !crate::conventions::subtracted_terms(t).is_empty()
            }
            _ => false,
        });
        if !relevant {
            continue;
        }
        for (at, c) in cells {
            if c.formula.is_some() && c.value == CellValue::Empty {
                keys.push((s.name.clone(), at.row, at.col));
            }
        }
    }
    if keys.is_empty() {
        return Values::new();
    }
    // a write must stay fast: evaluation that takes longer is skipped (rules then use cached values)
    match crate::calc::raw_values(bytes, keys.clone(), std::time::Duration::from_secs(5)) {
        Ok(vals) => keys
            .into_iter()
            .zip(vals)
            .filter(|(_, v)| *v != CellValue::Empty)
            .map(|((s, r, c), v)| ((s, CellRef { row: r, col: c }), v))
            .collect(),
        Err(_) => Values::new(),
    }
}

/// Font colour per style index (`#RRGGBB`, black when unset).
fn font_colours(w: &mut Workbook) -> Vec<String> {
    let Ok(st) = w.styles() else { return vec![] };
    st.xfs
        .iter()
        .map(|x| {
            st.fonts
                .get(x.font as usize)
                .and_then(|f| f.color.as_ref())
                .and_then(|c| st.color_hex(c))
                .unwrap_or_else(|| "#000000".into())
        })
        .collect()
}

#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
fn sheet_findings(
    si: usize,
    s: &SheetCells,
    all: &[Option<SheetCells>],
    colours: &[String],
    scope: Option<&HashSet<(usize, CellRef)>>,
    all_rules: bool,
    write_mode: bool,
    out: &mut Vec<Finding>,
) {
    let in_scope = |at: CellRef| scope.is_none_or(|sc| sc.contains(&(si, at)));
    let lookup_sheet = |name: &Option<String>| -> Option<&SheetCells> {
        match name {
            None => Some(s),
            Some(n) => all.iter().flatten().find(|x| x.name.eq_ignore_ascii_case(n)),
        }
    };
    // Constant numbers on this sheet, by value (for typed-assumption).
    let mut inputs: HashMap<u64, CellRef> = HashMap::new();
    {
        let mut v: Vec<(&CellRef, &Cell)> = s.cells.iter().collect();
        v.sort_by_key(|(a, _)| (a.row, a.col));
        for (at, c) in v {
            if let (None, CellValue::Number(n)) = (&c.formula, &c.value) {
                inputs.entry(n.to_bits()).or_insert(*at);
            }
        }
    }
    // Sign conventions stated on the sheet: a note asking for deductions as negative numbers,
    // and labels that spell out a subtraction ("NOPAT (EBIT - Tax)" subtracts "tax").
    let mut neg_note: Option<(CellRef, String)> = None;
    let mut subtracted: Vec<(CellRef, String, String)> = vec![];
    {
        let mut texts: Vec<(&CellRef, &str)> =
            s.cells.iter().filter_map(|(at, c)| text_of(Some(c)).map(|t| (at, t))).collect();
        texts.sort_by_key(|(a, _)| (a.row, a.col));
        for (at, t) in texts {
            if neg_note.is_none() && crate::conventions::negative_note(t) {
                neg_note = Some((*at, t.trim().to_string()));
            }
            for term in crate::conventions::subtracted_terms(t) {
                subtracted.push((*at, t.trim().to_string(), term));
            }
        }
    }
    let mut shapes: HashMap<CellRef, String> = HashMap::new();
    for (at, c) in &s.cells {
        if let Some(f) = &c.formula {
            shapes.insert(*at, shape(f, *at));
        }
    }
    let sh = |r: u32, c: u32| -> Option<&String> {
        if r == 0 || c == 0 {
            None
        } else {
            shapes.get(&CellRef { row: r, col: c })
        }
    };
    // The shape two cells above (or below) when both cells on that side share it: models are
    // laid out in rows, so a column only counts as a run when it is longer.
    let vert_run = |at: CellRef, dir: i64| -> Option<&String> {
        let r1 = at.row as i64 + dir;
        let r2 = at.row as i64 + 2 * dir;
        if r2 < 1 {
            return None;
        }
        let a = sh(r1 as u32, at.col)?;
        (sh(r2 as u32, at.col)? == a).then_some(a)
    };
    let mut push = |rule: &'static str, at: CellRef, message: String, key: String| {
        out.push(Finding { rule, sheet: si, at, message, key });
    };
    let mut cells: Vec<(&CellRef, &Cell)> = s.cells.iter().collect();
    cells.sort_by_key(|(a, _)| (a.row, a.col));
    for (&at, c) in cells {
        if !in_scope(at) {
            continue;
        }
        let Some(f) = &c.formula else {
            // number-among-formulas
            let input_sheet = {
                let n = s.name.to_lowercase();
                n.contains("assum") || n.contains("input")
            };
            if is_num(Some(c)) && !input_sheet {
                let pairs = [
                    (sh(at.row, at.col.wrapping_sub(1)), sh(at.row, at.col + 1), "left and right"),
                    (vert_run(at, -1), vert_run(at, 1), "above and below"),
                ];
                for (a, b, side) in pairs {
                    if let (Some(a), Some(b)) = (a, b) {
                        if a == b && !a.is_empty() {
                            let n = match c.value {
                                CellValue::Number(n) => crate::util::num(n).to_string(),
                                _ => String::new(),
                            };
                            push(
                                "number-among-formulas",
                                at,
                                format!("typed value {n}; the cells {side} hold the same formula"),
                                format!("num:{side}"),
                            );
                            break;
                        }
                    }
                }
            }
            continue;
        };
        let b = f.as_bytes();
        let toks = refs::scan(f);
        let rtoks: Vec<&refs::RefTok> = toks
            .iter()
            .filter_map(|t| match t {
                Tok::Ref(r) => Some(r),
                _ => None,
            })
            .collect();
        let key = shapes.get(&at).cloned().unwrap_or_default();
        let fx = format!("={f}");
        // error
        if f.contains("#REF!") {
            push("error", at, format!("{fx} contains #REF! (a deleted reference)"), key.clone());
        } else if let CellValue::Error(e) = &c.value {
            push("error", at, format!("{fx} → {e}"), key.clone());
        }
        let cs = calls(f, &toks);
        // double-count: SUM(range) + cell inside it; SUM over a subtotal of its own rows
        for call in cs.iter().filter(|c| c.name == "SUM") {
            let inner: Vec<&&refs::RefTok> =
                rtoks.iter().filter(|r| r.start > call.span.0 && r.end <= call.span.1).collect();
            for r in &rtoks {
                if r.start > call.span.0 && r.end <= call.span.1 || r.area.kind != AreaKind::Cell {
                    continue;
                }
                let added = matches!(prev_char(b, r.start), Some(b'+'))
                    || (matches!(next_char(b, r.end), Some(b'+')) && r.end <= call.span.0);
                if !added {
                    continue;
                }
                if let Some(big) = inner.iter().find(|x| {
                    x.area.kind == AreaKind::Range
                        && x.sheet.as_deref().map(str::to_lowercase) == r.sheet.as_deref().map(str::to_lowercase)
                        && x.area.contains(r.area.r1, r.area.c1)
                }) {
                    push(
                        "double-count",
                        at,
                        format!("{fx}: {} is inside SUM({}) and added again", area_text(&r.area), area_text(&big.area)),
                        key.clone(),
                    );
                }
            }
            for x in &inner {
                let a = &x.area;
                if a.kind != AreaKind::Range || !same_sheet(&x.sheet, &s.name) || a.c1 != a.c2 || a.r2 < a.r1 + 2 {
                    continue;
                }
                let Some(src) = lookup_sheet(&x.sheet) else { continue };
                for r in a.r1..=a.r2.min(a.r1 + 500) {
                    let Some(sub) = src.get(r, a.c1) else { continue };
                    let Some(sf) = &sub.formula else { continue };
                    let st = refs::scan(sf);
                    let sub_calls = calls(sf, &st);
                    let Some(sc) = sub_calls.first().filter(|c| c.name == "SUM" || c.name == "SUBTOTAL") else {
                        continue;
                    };
                    let _ = sc;
                    let covered = refs::refs(sf).iter().any(|y| {
                        y.sheet.is_none()
                            && y.area.kind == AreaKind::Range
                            && y.area.c1 == a.c1
                            && y.area.c2 == a.c1
                            && y.area.r1 >= a.r1
                            && y.area.r2 <= a.r2
                            && !(y.area.r1 <= r && r <= y.area.r2)
                    });
                    let pure = {
                        let t = sf.trim().to_ascii_uppercase();
                        t.starts_with("SUM(")
                            && t.ends_with(')')
                            && t[4..t.len() - 1].chars().all(|c| c != '(' && c != ')')
                    };
                    if covered && pure {
                        push(
                            "double-count",
                            at,
                            format!(
                                "{fx}: the range includes the subtotal {} (={sf}), so its rows count twice",
                                CellRef { row: r, col: a.c1 }.to_a1()
                            ),
                            key.clone(),
                        );
                        break;
                    }
                }
            }
        }
        // double-count: the same cell twice in a chain of additions/subtractions
        {
            // a top-level term (depth 0, or directly inside SUM(...)) between + and -
            let additive = |r: &refs::RefTok| {
                let d = depth_at(b, r.start);
                let in_sum = cs.iter().any(|c| {
                    c.name == "SUM" && r.start > c.span.0 && r.end <= c.span.1 && depth_at(b, c.span.0) + 1 == d
                });
                (d == 0 || in_sum)
                    && matches!(prev_char(b, r.start), None | Some(b'+' | b'-' | b'(' | b','))
                    && matches!(next_char(b, r.end), None | Some(b'+' | b'-' | b')' | b','))
            };
            let mut seen: HashMap<String, usize> = HashMap::new();
            for r in rtoks.iter().filter(|r| r.area.kind == AreaKind::Cell && additive(r)) {
                let k = format!("{}!{}", r.sheet.clone().unwrap_or_default().to_lowercase(), area_text(&r.area));
                *seen.entry(k).or_default() += 1;
            }
            if let Some((k, _)) = seen.iter().find(|(_, n)| **n >= 2) {
                let cell = k.split_once('!').map(|x| x.1).unwrap_or(k);
                push("double-count", at, format!("{fx}: {cell} appears twice in the sum"), key.clone());
            }
        }
        // self-reference (ROW/COLUMN-style functions read only the address)
        let address_only = cs
            .iter()
            .any(|c| matches!(c.name.as_str(), "ROW" | "COLUMN" | "ROWS" | "COLUMNS" | "CELL" | "OFFSET" | "INDIRECT"));
        if !address_only {
            if let Some(r) = rtoks
                .iter()
                .find(|r| same_sheet(&r.sheet, &s.name) && !r.multi_or_external && r.area.contains(at.row, at.col))
            {
                push(
                    "self-reference",
                    at,
                    format!("{fx} reads its own cell through {}", area_text(&r.area)),
                    key.clone(),
                );
            }
        }
        // no-references
        let has_names = toks.iter().any(|t| match t {
            Tok::Name { name, .. } => !matches!(name.to_ascii_uppercase().as_str(), "TRUE" | "FALSE"),
            Tok::Struct(_) => true,
            _ => false,
        });
        if rtoks.is_empty() && !has_names && !cs.iter().any(|c| NO_ARG_OK.contains(&c.name.as_str())) {
            push("no-references", at, format!("{fx} has no cell references: link it to its inputs"), "noref".into());
        }
        // inconsistent with both neighbours (write checks and --all: legitimate breaks such as
        // the first forecast column or an annual total between quarters are common in models)
        let own = shapes.get(&at).filter(|_| all_rules || write_mode);
        for (a, bb, side) in [
            (sh(at.row, at.col.wrapping_sub(1)), sh(at.row, at.col + 1), "left and right"),
            (vert_run(at, -1), vert_run(at, 1), "above and below"),
        ] {
            if let (Some(a), Some(bb), Some(own)) = (a, bb, own) {
                if a == bb && a != own {
                    let (nr, nc) = if side == "left and right" { (at.row, at.col - 1) } else { (at.row - 1, at.col) };
                    let nf = s.get(nr, nc).and_then(|x| x.formula.clone()).unwrap_or_default();
                    push(
                        "inconsistent",
                        at,
                        format!(
                            "{fx} differs from the cells {side}, which agree ({} has ={nf})",
                            CellRef { row: nr, col: nc }.to_a1()
                        ),
                        format!("{key}|{side}"),
                    );
                    break;
                }
            }
        }
        // range-stops-short: an aggregate over part of the row/column, with numbers between it and the formula
        for call in cs.iter().filter(|c| AGGREGATES.contains(&c.name.as_str())) {
            for r in rtoks.iter().filter(|r| r.start > call.span.0 && r.end <= call.span.1) {
                let a = &r.area;
                if !same_sheet(&r.sheet, &s.name) || !matches!(a.kind, AreaKind::Range) {
                    continue;
                }
                let (gap, what): (Vec<CellRef>, &str) = if a.r1 == a.r2 && a.r1 == at.row && a.c2 + 1 < at.col {
                    ((a.c2 + 1..at.col).map(|c| CellRef { row: at.row, col: c }).collect(), "row")
                } else if a.c1 == a.c2 && a.c1 == at.col && a.r2 + 1 < at.row {
                    ((a.r2 + 1..at.row).map(|r| CellRef { row: r, col: at.col }).collect(), "column")
                } else {
                    continue;
                };
                if gap.len() <= 3
                    && gap.iter().all(|g| {
                        is_num(s.cells.get(g)) && s.cells.get(g).is_some_and(|x| x.formula.is_none() || what == "row")
                    })
                {
                    push(
                        "range-stops-short",
                        at,
                        format!(
                            "{fx}: {}({}) leaves out {} between the range and the formula",
                            call.name,
                            area_text(a),
                            gap.iter().map(|g| g.to_a1()).collect::<Vec<_>>().join(", ")
                        ),
                        key.clone(),
                    );
                }
            }
        }
        // text-in-arithmetic
        for r in rtoks.iter().filter(|r| r.area.kind == AreaKind::Cell && !r.multi_or_external) {
            let op = |c: Option<u8>| matches!(c, Some(b'+' | b'-' | b'*' | b'/' | b'^'));
            let pc = prev_char(b, r.start);
            // `=+A1` / `(+A1` is a plain link (Excel returns the text), not arithmetic
            let unary_plus = pc == Some(b'+') && {
                let mut k = r.start;
                while k > 0 && b[k - 1] != b'+' {
                    k -= 1;
                }
                matches!(prev_char(b, k.saturating_sub(1)), None | Some(b'(' | b','))
            };
            if !((op(pc) && !unary_plus) || op(next_char(b, r.end))) {
                continue;
            }
            let Some(src) = lookup_sheet(&r.sheet) else { continue };
            if let Some(t) = text_of(src.get(r.area.r1, r.area.c1)) {
                if t.trim().parse::<f64>().is_err() {
                    push(
                        "text-in-arithmetic",
                        at,
                        format!(
                            "{fx}: {} holds text ({:?}), not a number",
                            area_text(&r.area),
                            crate::util::truncate(t, 40)
                        ),
                        key.clone(),
                    );
                    break;
                }
            }
        }
        // approximate-match
        for call in &cs {
            let arg = |i: usize| call.args.get(i).map(|(x, y)| f[*x..*y].trim().to_ascii_uppercase());
            let approx = match call.name.as_str() {
                "MATCH" => call.args.len() == 2 || matches!(arg(2).as_deref(), Some("1" | "TRUE" | "-1")),
                "VLOOKUP" | "HLOOKUP" => call.args.len() == 3 || matches!(arg(3).as_deref(), Some("1" | "TRUE" | "")),
                _ => false,
            };
            if approx {
                push(
                    "approximate-match",
                    at,
                    format!("{fx}: {} uses approximate match (exact match is 0/FALSE)", call.name),
                    key.clone(),
                );
            }
        }
        // pasted-constant: long literal inside a formula that has references
        if !rtoks.is_empty() {
            if let Some(l) = literals(f, &toks).into_iter().find(|l| significant_digits(l) >= 5) {
                push("pasted-constant", at, format!("{fx}: the constant {l} looks like a pasted result"), key.clone());
            }
        }
        // typed-assumption: a literal equal to a constant input on the sheet
        if !rtoks.is_empty() || write_mode {
            for l in literals(f, &toks) {
                let Ok(x) = l.parse::<f64>() else { continue };
                // whole numbers (days, months, units, round amounts) coincide too often
                let trivial = (x.fract() == 0.0 && x.abs() < 10_000.0) || x == 0.5;
                if trivial {
                    continue;
                }
                if let Some(src) = inputs.get(&x.to_bits()).filter(|src| **src != at) {
                    push(
                        "typed-assumption",
                        at,
                        format!(
                            "{fx}: {l} is the value of {} (an input): reference the cell so the model follows it",
                            src.to_a1()
                        ),
                        format!("{key}|{l}"),
                    );
                    break;
                }
            }
        }
        // unlike-row (write checks): the next two formulas on one side agree, this one differs,
        // and the other side has no formula
        if write_mode {
            if let Some(own) = shapes.get(&at) {
                let l1 = sh(at.row, at.col.wrapping_sub(1));
                let r1 = sh(at.row, at.col + 1);
                let r2 = sh(at.row, at.col + 2);
                let l2 = if at.col > 2 { sh(at.row, at.col - 2) } else { None };
                let hit = match (l1, r1) {
                    (None, Some(a)) => r2 == Some(a) && a != own,
                    (Some(a), None) => l2 == Some(a) && a != own,
                    _ => false,
                };
                if hit {
                    let n = if l1.is_none() {
                        CellRef { row: at.row, col: at.col + 1 }
                    } else {
                        CellRef { row: at.row, col: at.col - 1 }
                    };
                    let nf = s.cells.get(&n).and_then(|x| x.formula.clone()).unwrap_or_default();
                    push(
                        "unlike-row",
                        at,
                        format!("{fx} differs from the rest of its row ({} has ={nf}); intended?", n.to_a1()),
                        key.clone(),
                    );
                }
            }
        }
        // empty-reference: a single-cell reference to an empty cell that sits inside a filled row
        // (values on both sides) or a formula column (formulas above and below), in a labelled row
        for r in rtoks.iter().filter(|r| r.area.kind == AreaKind::Cell && !r.multi_or_external) {
            let Some(src) = lookup_sheet(&r.sheet) else { continue };
            let (rr, rc) = (r.area.r1, r.area.c1);
            let empty = |c: Option<&Cell>| {
                c.is_none_or(|c| c.formula.is_none() && matches!(&c.value, CellValue::Empty))
                    || c.is_some_and(|c| {
                        c.formula.is_none() && matches!(&c.value, CellValue::String(t) if t.trim().is_empty())
                    })
            };
            if !empty(src.get(rr, rc)) {
                continue;
            }
            let val =
                |c: Option<&Cell>| c.is_some_and(|c| c.formula.is_some() || matches!(c.value, CellValue::Number(_)));
            // the row holds values on both sides of the empty cell (a column of formulas above and
            // below is not enough: forecast rows are often legitimately empty)
            let hole = val(src.get(rr, rc.wrapping_sub(1))) && val(src.get(rr, rc + 1));
            if hole && row_label(src, CellRef { row: rr, col: rc }).is_some() {
                let what = if same_sheet(&r.sheet, &s.name) {
                    area_text(&r.area)
                } else {
                    format!("{}!{}", quote_sheet(&src.name), area_text(&r.area))
                };
                push(
                    "empty-reference",
                    at,
                    format!("{fx} reads {what}, which is empty while the cells on both sides of it hold values: fill it, or point at the right cell"),
                    format!("{key}|{what}"),
                );
                break;
            }
        }
        // sign-convention / label-sign (need the formula's value: cached, or evaluated by the caller)
        let note_covers =
            |label: &str| neg_note.as_ref().is_some_and(|(_, t)| crate::conventions::note_covers(t, label));
        if let (CellValue::Number(v), Some(label)) = (&c.value, row_label(s, at)) {
            let v = *v;
            if crate::conventions::is_deduction(&label) && v.abs() > 1e-9 {
                let sub = subtracted
                    .iter()
                    .find(|(lat, _, term)| lat.row != at.row && crate::conventions::names_term(&label, term));
                if let Some((lat, ltext, _)) = sub {
                    if v < 0.0 {
                        push(
                            "label-sign",
                            at,
                            format!(
                                "{fx} = {} is negative, but the label {:?} ({}) subtracts it: keep it positive and subtract it there, or the result moves the wrong way",
                                crate::util::num(v),
                                crate::util::truncate(ltext, 50),
                                lat.to_a1()
                            ),
                            format!("{key}|ls"),
                        );
                    }
                } else if let Some((nat, ntext)) = neg_note.as_ref().filter(|_| note_covers(&label)) {
                    if v > 0.0 {
                        push(
                            "sign-convention",
                            at,
                            format!(
                                "{:?} = {} is positive, but the note in {} says {:?}: make it negative and add it where it is used (the grader follows the sheet's note)",
                                crate::util::truncate(&label, 40),
                                crate::util::num(v),
                                nat.to_a1(),
                                crate::util::truncate(ntext, 70)
                            ),
                            format!("{key}|sc"),
                        );
                    }
                }
            }
            // a label that spells out "A - B" while the formula only adds a term that names B
            for term in crate::conventions::subtracted_terms(&label) {
                if f.contains('-') {
                    break;
                }
                let adds_term = rtoks.iter().any(|r| {
                    r.area.kind == AreaKind::Cell
                        && same_sheet(&r.sheet, &s.name)
                        && row_label(s, CellRef { row: r.area.r1, col: r.area.c1 })
                            .is_some_and(|l| crate::conventions::names_term(&l, &term))
                });
                if adds_term {
                    push(
                        "label-sign",
                        at,
                        format!(
                            "{fx}: the label {:?} subtracts {term}, but the formula adds it: keep {term} positive and subtract it, as the label says",
                            crate::util::truncate(&label, 50)
                        ),
                        format!("{key}|lo"),
                    );
                    break;
                }
            }
        }
        // link-label / link-period: the formula is a single reference (sign and parentheses allowed)
        let core = f.trim().trim_start_matches(['+', '-', '(']).trim_end_matches(')').trim();
        if rtoks.len() == 1 && rtoks[0].area.kind == AreaKind::Cell && !rtoks[0].multi_or_external {
            let r = rtoks[0];
            let whole = core.len() == r.end - r.start || f[r.start..r.end].trim() == core;
            if whole {
                if let Some(src) = lookup_sheet(&r.sheet) {
                    let to = CellRef { row: r.area.r1, col: r.area.c1 };
                    let cross = !same_sheet(&r.sheet, &s.name);
                    if let (true, Some(l1), Some(l2)) = (all_rules, row_label(s, at), row_label(src, to)) {
                        let (w1, w2) = (words(&l1), words(&l2));
                        if !w1.is_empty() && !w2.is_empty() && w1.is_disjoint(&w2) && (cross || to.row != at.row) {
                            push(
                                "link-label",
                                at,
                                format!(
                                    "{fx}: row {:?} reads row {:?}",
                                    crate::util::truncate(&l1, 40),
                                    crate::util::truncate(&l2, 40)
                                ),
                                format!("{key}|{l1}|{l2}"),
                            );
                        }
                    }
                    if cross {
                        if let (Some(p1), Some(p2)) = (period_header(s, at), period_header(src, to)) {
                            if p1 != p2 {
                                push(
                                    "link-period",
                                    at,
                                    format!("{fx}: this column is {p1}, the source column is {p2}"),
                                    format!("{key}|{p1}|{p2}"),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    // colour-coding
    if colours.is_empty() {
        return;
    }
    let class = |c: &Cell| -> Option<&'static str> {
        match &c.formula {
            None if matches!(c.value, CellValue::Number(_)) => Some("input"),
            None => None,
            Some(f) => {
                Some(if refs::refs(f).iter().any(|r| !same_sheet(&r.sheet, &s.name)) { "link" } else { "formula" })
            }
        }
    };
    let colour = |c: &Cell| colours.get(c.style.unwrap_or(0) as usize).cloned().unwrap_or_else(|| "#000000".into());
    let mut counts: BTreeMap<&str, BTreeMap<String, usize>> = BTreeMap::new();
    for c in s.cells.values() {
        if let Some(k) = class(c) {
            *counts.entry(k).or_default().entry(colour(c)).or_default() += 1;
        }
    }
    let dominant = |k: &str| -> Option<String> {
        let m = counts.get(k)?;
        let total: usize = m.values().sum();
        let (col, n) = m.iter().max_by_key(|(_, n)| **n)?;
        (total >= 5 && *n * 10 >= total * 7).then(|| col.clone())
    };
    // Only a dedicated link colour is a convention we can check reliably (green links to other
    // sheets): many models also colour assumption formulas like inputs, or leave inputs black.
    let (di, df, dl) = (dominant("input"), dominant("formula"), dominant("link"));
    let Some(dl) = dl else { return };
    let df = df.unwrap_or_else(|| "#000000".into());
    if dl == df || di.as_ref() == Some(&dl) {
        return;
    }
    let mut cells: Vec<(&CellRef, &Cell)> = s.cells.iter().collect();
    cells.sort_by_key(|(a, _)| (a.row, a.col));
    for (&at, c) in cells {
        if !in_scope(at) {
            continue;
        }
        let Some(k) = class(c) else { continue };
        let col = colour(c);
        let msg = match k {
            "link" if col != dl => format!("a link to another sheet in {col}; links on this sheet are {dl}"),
            _ => continue,
        };
        out.push(Finding { rule: "colour-coding", sheet: si, at, message: msg, key: format!("{k}|{col}") });
    }
}

pub fn findings(
    w: &mut Workbook,
    only: Option<&HashSet<String>>,
    scope: Option<&HashSet<(usize, CellRef)>>,
    all_rules: bool,
    write_mode: bool,
) -> R<Vec<Finding>> {
    findings_with(w, only, scope, all_rules, write_mode, None)
}

pub fn findings_with(
    w: &mut Workbook,
    only: Option<&HashSet<String>>,
    scope: Option<&HashSet<(usize, CellRef)>>,
    all_rules: bool,
    write_mode: bool,
    values: Option<&Values>,
) -> R<Vec<Finding>> {
    let sheets = load(w, only, values)?;
    let colours = font_colours(w);
    let mut out = vec![];
    for (si, s) in sheets.iter().enumerate() {
        if let Some(s) = s {
            sheet_findings(si, s, &sheets, &colours, scope, all_rules, write_mode, &mut out);
        }
    }
    Ok(out)
}

/// Group neighbouring findings with the same rule and key into ranges.
fn group(fs: &[Finding]) -> Vec<(Finding, Range, usize)> {
    let mut by: BTreeMap<(usize, &str, usize, &str), Vec<&Finding>> = BTreeMap::new();
    let order = |r: &str| RULES.iter().position(|(id, _)| *id == r).unwrap_or(99);
    for f in fs {
        by.entry((order(f.rule), f.rule, f.sheet, f.key.as_str())).or_default().push(f);
    }
    let mut out = vec![];
    for (_, mut v) in by {
        v.sort_by_key(|f| (f.at.row, f.at.col));
        let mut used = vec![false; v.len()];
        for i in 0..v.len() {
            if used[i] {
                continue;
            }
            used[i] = true;
            let mut rg = Range { first: v[i].at, last: v[i].at };
            let mut n = 1;
            // extend along the row, else down the column
            let mut j = i + 1;
            while j < v.len() && v[j].at.row == rg.last.row && v[j].at.col == rg.last.col + 1 && !used[j] {
                used[j] = true;
                rg.last = v[j].at;
                n += 1;
                j += 1;
            }
            if n == 1 {
                loop {
                    let next = CellRef { row: rg.last.row + 1, col: rg.last.col };
                    match v.iter().position(|f| f.at == next) {
                        Some(k) if !used[k] => {
                            used[k] = true;
                            rg.last = next;
                            n += 1;
                        }
                        _ => break,
                    }
                }
            }
            out.push((v[i].clone(), rg, n));
        }
    }
    out
}

pub fn to_json(w: &Workbook, fs: &[Finding], max: usize, since: bool) -> Value {
    let names = w.sheet_names();
    let mut by_rule = serde_json::Map::new();
    for f in fs {
        let e = by_rule.entry(f.rule.to_string()).or_insert(json!(0));
        *e = json!(e.as_u64().unwrap_or(0) + 1);
    }
    let groups = group(fs);
    let items: Vec<Value> = groups
        .iter()
        .take(max)
        .map(|(f, rg, n)| {
            json!({
                "rule": f.rule,
                "cells": format!("{}!{}", quote_sheet(&names[f.sheet]), rg.to_a1()),
                "count": n,
                "message": f.message,
            })
        })
        .collect();
    let mut v = json!({
        "count": fs.len(),
        "by_rule": by_rule,
        "findings": items,
        "groups": groups.len(),
        "rules": RULES.iter().filter(|(id, _)| by_rule.contains_key(*id)).map(|(id, d)| json!({"rule": id, "means": d})).collect::<Vec<_>>(),
    });
    if since {
        v["scope"] = json!("new since the earlier file");
    }
    v
}

pub fn audit(
    bytes: &[u8],
    target: Option<&str>,
    sheet: Option<&str>,
    since: Option<&[u8]>,
    max: usize,
    all_rules: bool,
) -> R<Value> {
    let mut w = Workbook::open(bytes.to_vec())?;
    let mut only: Option<HashSet<String>> = None;
    let mut scope: Option<HashSet<(usize, CellRef)>> = None;
    if let Some(t) = target.or(sheet) {
        let meta = crate::meta::Meta::load(&mut w)?;
        let res = crate::read::resolve(&mut w, &meta, t, sheet)?;
        let si = w.sheet_names().iter().position(|n| *n == res.sheet).unwrap_or(0);
        only = Some([res.sheet.clone()].into_iter().collect());
        if res.kind != "sheet" {
            let r = res.range;
            let mut sc = HashSet::new();
            for row in r.first.row..=r.last.row.min(r.first.row + 100_000) {
                for col in r.first.col..=r.last.col.min(r.first.col + 2_000) {
                    sc.insert((si, CellRef { row, col }));
                }
            }
            scope = Some(sc);
        }
    }
    let vals = missing_values(bytes, only.as_ref(), EVAL_MAX_BYTES);
    let mut fs = findings_with(&mut w, only.as_ref(), scope.as_ref(), all_rules, false, Some(&vals))?;
    if let Some(before) = since {
        let mut wb = Workbook::open(before.to_vec())?;
        let bvals = missing_values(before, only.as_ref(), EVAL_MAX_BYTES);
        let prev = findings_with(&mut wb, only.as_ref(), None, all_rules, false, Some(&bvals))?;
        let bnames = wb.sheet_names();
        let anames = w.sheet_names();
        let prev_keys: HashSet<(&str, String, CellRef)> =
            prev.iter().map(|f| (f.rule, bnames[f.sheet].clone(), f.at)).collect();
        fs.retain(|f| !prev_keys.contains(&(f.rule, anames[f.sheet].clone(), f.at)));
    }
    Ok(to_json(&w, &fs, max, since.is_some()))
}

/// Value-based rules (signs) evaluate formulas that have no cached value only on files up to
/// this size; larger files are audited on cached values alone.
pub const EVAL_MAX_BYTES: usize = 3_000_000;

/// Findings on the cells a write changed that were not there before (for write reports).
pub fn new_on_cells(before: &[u8], after: &[u8], changed: &[(String, CellRef)]) -> R<Option<Value>> {
    // Large files: skip the automatic check (indexing their sheets twice costs seconds);
    // `audit` still runs on them when asked.
    if changed.is_empty() || after.len() > 15_000_000 {
        return Ok(None);
    }
    let mut w = Workbook::open(after.to_vec())?;
    let names = w.sheet_names();
    let mut scope = HashSet::new();
    let mut only = HashSet::new();
    for (s, at) in changed {
        if let Some(si) = names.iter().position(|n| n == s) {
            scope.insert((si, *at));
            only.insert(s.clone());
        }
    }

    let vals = missing_values(after, Some(&only), EVAL_MAX_BYTES);
    let mut fs = findings_with(&mut w, Some(&only), Some(&scope), false, true, Some(&vals))?;
    if fs.is_empty() {
        return Ok(None);
    }
    let mut wb = Workbook::open(before.to_vec())?;
    let bnames = wb.sheet_names();
    let bscope: HashSet<(usize, CellRef)> =
        scope.iter().filter_map(|(si, at)| bnames.iter().position(|n| *n == names[*si]).map(|b| (b, *at))).collect();
    let prev = findings(&mut wb, Some(&only), Some(&bscope), false, true)?;
    let prev_keys: HashSet<(&str, String, CellRef)> =
        prev.iter().map(|f| (f.rule, bnames[f.sheet].clone(), f.at)).collect();
    fs.retain(|f| !prev_keys.contains(&(f.rule, names[f.sheet].clone(), f.at)));
    if fs.is_empty() {
        return Ok(None);
    }
    Ok(Some(to_json(&w, &fs, 20, true)))
}

pub fn audit_text(v: &Value) -> String {
    let n = v["count"].as_u64().unwrap_or(0);
    if n == 0 {
        return format!(
            "audit: no findings{}\n",
            if v["scope"].is_string() { " (new since the earlier file)" } else { "" }
        );
    }
    let mut s = format!(
        "audit: {n} finding(s){} — patterns that are often bugs; check each, change only what is wrong\n",
        if v["scope"].is_string() { " new since the earlier file" } else { "" }
    );
    let mut last = "";
    for f in v["findings"].as_array().into_iter().flatten() {
        let rule = f["rule"].as_str().unwrap_or("");
        if rule != last {
            let means = RULES.iter().find(|(id, _)| *id == rule).map(|(_, d)| *d).unwrap_or("");
            s.push_str(&format!("{rule} ({}): {means}\n", v["by_rule"][rule]));
            last = rule;
        }
        let more = f["count"].as_u64().filter(|c| *c > 1).map(|c| format!(" [{c} cells]")).unwrap_or_default();
        s.push_str(&format!(
            "  {}{more}: {}\n",
            f["cells"].as_str().unwrap_or(""),
            f["message"].as_str().unwrap_or("")
        ));
    }
    let shown = v["findings"].as_array().map_or(0, Vec::len) as u64;
    if let Some(g) = v["groups"].as_u64().filter(|g| *g > shown) {
        s.push_str(&format!("  …{} more group(s): narrow with a sheet or range, or raise --max-cells\n", g - shown));
    }
    s
}
