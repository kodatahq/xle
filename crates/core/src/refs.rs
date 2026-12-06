//! Formula reference scanning and rewriting.
//!
//! A light lexer over formula text (as stored in the file, without the leading
//! `=`) that finds A1 references (with their sheet qualifier), structured
//! references (`Table[Column]`), defined-name-like identifiers and function
//! names, and lets callers rewrite references in place. Everything that is not
//! a rewritten reference is copied byte for byte.

use crate::cellref::{col_to_letters, MAX_COL, MAX_ROW};

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'.' || c == b'\\' || c >= 0x80
}

/// Shape of an A1 area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaKind {
    /// `A1`
    Cell,
    /// `A1:B2`
    Range,
    /// `A:C`
    Cols,
    /// `1:3`
    Rows,
}

/// An A1 area with absolute markers. For `Cols` the rows are 1..MAX_ROW and
/// for `Rows` the columns are 1..MAX_COL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub kind: AreaKind,
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
    pub abs_r1: bool,
    pub abs_c1: bool,
    pub abs_r2: bool,
    pub abs_c2: bool,
}

impl Area {
    pub fn contains(&self, row: u32, col: u32) -> bool {
        row >= self.r1 && row <= self.r2 && col >= self.c1 && col <= self.c2
    }

    /// Render back to A1 text, keeping absolute markers.
    pub fn to_text(&self) -> String {
        let c = |abs: bool, v: u32| format!("{}{}", if abs { "$" } else { "" }, col_to_letters(v));
        let r = |abs: bool, v: u32| format!("{}{}", if abs { "$" } else { "" }, v);
        match self.kind {
            AreaKind::Cell => format!("{}{}", c(self.abs_c1, self.c1), r(self.abs_r1, self.r1)),
            AreaKind::Range => format!(
                "{}{}:{}{}",
                c(self.abs_c1, self.c1),
                r(self.abs_r1, self.r1),
                c(self.abs_c2, self.c2),
                r(self.abs_r2, self.r2)
            ),
            AreaKind::Cols => format!("{}:{}", c(self.abs_c1, self.c1), c(self.abs_c2, self.c2)),
            AreaKind::Rows => format!("{}:{}", r(self.abs_r1, self.r1), r(self.abs_r2, self.r2)),
        }
    }
}

/// A reference found in formula text.
#[derive(Debug, Clone, PartialEq)]
pub struct RefTok {
    /// Byte span of the whole reference, sheet prefix included.
    pub start: usize,
    pub end: usize,
    /// Byte offset where the area part (after `!`) begins.
    pub area_start: usize,
    /// Sheet name (unquoted) when qualified; `None` means the formula's own sheet.
    pub sheet: Option<String>,
    /// `Sheet1:Sheet3!A1` (3-D) or `[1]Sheet1!A1` (external): never rewritten.
    pub multi_or_external: bool,
    pub area: Area,
}

/// A structured reference `Table[...]` or `[...]` (unqualified, inside a table).
#[derive(Debug, Clone, PartialEq)]
pub struct StructTok {
    pub start: usize,
    pub end: usize,
    pub table: Option<String>,
    /// Span of the bracketed part, brackets included.
    pub body: (usize, usize),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ref(RefTok),
    Struct(StructTok),
    /// Function name (identifier followed by `(`), upper-cased, `_xlfn.` kept.
    Func {
        start: usize,
        end: usize,
        name: String,
    },
    /// Other identifier: defined name, TRUE/FALSE, etc.
    Name {
        start: usize,
        end: usize,
        name: String,
    },
}

struct Part {
    abs: bool,
    val: u32,
    len: usize,
}

fn letters(b: &[u8]) -> Option<Part> {
    let mut i = 0;
    let abs = b.first() == Some(&b'$');
    if abs {
        i += 1;
    }
    let s = i;
    let mut v: u32 = 0;
    while i < b.len() && b[i].is_ascii_alphabetic() && i - s < 4 {
        v = v * 26 + (b[i].to_ascii_uppercase() - b'A' + 1) as u32;
        i += 1;
    }
    let n = i - s;
    if n == 0 || n > 3 || v > MAX_COL {
        return None;
    }
    Some(Part { abs, val: v, len: i })
}

fn digits(b: &[u8]) -> Option<Part> {
    let mut i = 0;
    let abs = b.first() == Some(&b'$');
    if abs {
        i += 1;
    }
    let s = i;
    let mut v: u64 = 0;
    while i < b.len() && b[i].is_ascii_digit() && i - s < 8 {
        v = v * 10 + (b[i] - b'0') as u64;
        i += 1;
    }
    if i == s || v == 0 || v > MAX_ROW as u64 {
        return None;
    }
    Some(Part { abs, val: v as u32, len: i })
}

fn end_ok(rest: &[u8]) -> bool {
    match rest.first() {
        None => true,
        Some(&c) => !(is_ident(c) || c == b'(' || c == b'$' || c == b'!' || c == b'['),
    }
}

/// Match an area at the start of `b`: `A1`, `A1:B2`, `A:C`, `1:3`.
fn match_area(b: &[u8]) -> Option<(usize, Area)> {
    if let Some(c) = letters(b) {
        if let Some(r) = digits(&b[c.len..]) {
            let len = c.len + r.len;
            // Range?
            if b.get(len) == Some(&b':') {
                let rest = &b[len + 1..];
                if let Some(c2) = letters(rest) {
                    if let Some(r2) = digits(&rest[c2.len..]) {
                        let l2 = len + 1 + c2.len + r2.len;
                        if end_ok(&b[l2..]) {
                            let (r1v, r2v) = (r.val.min(r2.val), r.val.max(r2.val));
                            let (c1v, c2v) = (c.val.min(c2.val), c.val.max(c2.val));
                            let (ar1, ar2) = if r.val <= r2.val { (r.abs, r2.abs) } else { (r2.abs, r.abs) };
                            let (ac1, ac2) = if c.val <= c2.val { (c.abs, c2.abs) } else { (c2.abs, c.abs) };
                            return Some((
                                l2,
                                Area {
                                    kind: AreaKind::Range,
                                    r1: r1v,
                                    c1: c1v,
                                    r2: r2v,
                                    c2: c2v,
                                    abs_r1: ar1,
                                    abs_c1: ac1,
                                    abs_r2: ar2,
                                    abs_c2: ac2,
                                },
                            ));
                        }
                    }
                }
            }
            if end_ok(&b[len..]) {
                return Some((
                    len,
                    Area {
                        kind: AreaKind::Cell,
                        r1: r.val,
                        c1: c.val,
                        r2: r.val,
                        c2: c.val,
                        abs_r1: r.abs,
                        abs_c1: c.abs,
                        abs_r2: r.abs,
                        abs_c2: c.abs,
                    },
                ));
            }
            return None;
        }
        if b.get(c.len) == Some(&b':') {
            if let Some(c2) = letters(&b[c.len + 1..]) {
                let len = c.len + 1 + c2.len;
                if end_ok(&b[len..]) && digits(&b[len..]).is_none() {
                    let (a, z) = if c.val <= c2.val { (&c, &c2) } else { (&c2, &c) };
                    return Some((
                        len,
                        Area {
                            kind: AreaKind::Cols,
                            r1: 1,
                            c1: a.val,
                            r2: MAX_ROW,
                            c2: z.val,
                            abs_r1: false,
                            abs_c1: a.abs,
                            abs_r2: false,
                            abs_c2: z.abs,
                        },
                    ));
                }
            }
        }
        return None;
    }
    if let Some(r) = digits(b) {
        if b.get(r.len) == Some(&b':') {
            if let Some(r2) = digits(&b[r.len + 1..]) {
                let len = r.len + 1 + r2.len;
                if end_ok(&b[len..]) {
                    let (a, z) = if r.val <= r2.val { (&r, &r2) } else { (&r2, &r) };
                    return Some((
                        len,
                        Area {
                            kind: AreaKind::Rows,
                            r1: a.val,
                            c1: 1,
                            r2: z.val,
                            c2: MAX_COL,
                            abs_r1: a.abs,
                            abs_c1: false,
                            abs_r2: z.abs,
                            abs_c2: false,
                        },
                    ));
                }
            }
        }
    }
    None
}

/// Skip a quoted run starting at `i` (which holds the quote char); returns the
/// index just past the closing quote.
fn skip_quoted(b: &[u8], mut i: usize) -> usize {
    let q = b[i];
    i += 1;
    while i < b.len() {
        if b[i] == q {
            if i + 1 < b.len() && b[i + 1] == q {
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    b.len()
}

/// Skip a bracket group starting at `i` (`[`); handles nesting and the `'`
/// escape used inside structured references. Returns the index past `]`.
fn skip_brackets(b: &[u8], mut i: usize) -> usize {
    let mut depth = 0;
    while i < b.len() {
        match b[i] {
            b'\'' => {
                i += 2;
                continue;
            }
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

/// Tokenize the interesting parts of a formula.
pub fn scan(formula: &str) -> Vec<Tok> {
    let b = formula.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            i = skip_quoted(b, i);
            continue;
        }
        let prev_ok = i == 0 || !(is_ident(b[i - 1]) || b[i - 1] == b']' || b[i - 1] == b'\'');
        // Quoted sheet prefix: 'My Sheet'!A1 or 'Sheet1:Sheet3'!A1 or '[1]Sheet'!A1
        if c == b'\'' {
            let q_end = skip_quoted(b, i);
            if b.get(q_end) == Some(&b'!') {
                let raw = &formula[i + 1..q_end - 1];
                let name = raw.replace("''", "'");
                let multi = name.contains(':') || name.starts_with('[');
                let a0 = q_end + 1;
                if let Some((len, area)) = match_area(&b[a0..]) {
                    out.push(Tok::Ref(RefTok {
                        start: i,
                        end: a0 + len,
                        area_start: a0,
                        sheet: Some(name),
                        multi_or_external: multi,
                        area,
                    }));
                    i = a0 + len;
                    continue;
                }
                // 'Sheet'!Name (sheet-scoped defined name): skip the identifier.
                let mut j = a0;
                while j < b.len() && (is_ident(b[j]) || b[j] == b'$') {
                    j += 1;
                }
                i = j.max(a0);
                continue;
            }
            i = q_end;
            continue;
        }
        if c == b'[' {
            // External workbook index `[1]Sheet!A1`, or unqualified structured ref.
            let e = skip_brackets(b, i);
            let inner = &b[i + 1..e.saturating_sub(1).max(i + 1)];
            if !inner.is_empty() && inner.iter().all(|x| x.is_ascii_digit()) && prev_ok {
                // External: [1]Sheet1!A1 — consume identifier and following ref, mark external.
                let mut j = e;
                while j < b.len() && (is_ident(b[j]) || b[j] == b':') {
                    j += 1;
                }
                if b.get(j) == Some(&b'!') {
                    let a0 = j + 1;
                    if let Some((len, area)) = match_area(&b[a0..]) {
                        out.push(Tok::Ref(RefTok {
                            start: i,
                            end: a0 + len,
                            area_start: a0,
                            sheet: Some(formula[e..j].to_string()),
                            multi_or_external: true,
                            area,
                        }));
                        i = a0 + len;
                        continue;
                    }
                    i = a0;
                    continue;
                }
                i = j.max(e);
                continue;
            }
            if prev_ok {
                out.push(Tok::Struct(StructTok { start: i, end: e, table: None, body: (i, e) }));
            }
            i = e;
            continue;
        }
        if prev_ok && (c == b'$' || is_ident(c)) && !(c == b'.') {
            // Identifier run (may include $ for refs).
            let mut j = i;
            while j < b.len() && (is_ident(b[j]) || b[j] == b'$') {
                j += 1;
            }
            // Unquoted sheet prefix: Sheet1!A1, Sheet1:Sheet3!A1
            let mut k = j;
            let mut multi = false;
            if b.get(k) == Some(&b':') {
                // Possible 3-D prefix `Sheet1:Sheet3!`
                let mut m = k + 1;
                while m < b.len() && is_ident(b[m]) {
                    m += 1;
                }
                if m > k + 1 && b.get(m) == Some(&b'!') && !b[i..j].contains(&b'$') {
                    multi = true;
                    k = m;
                }
            }
            if b.get(k) == Some(&b'!') && !b[i..j].contains(&b'$') && !b[i].is_ascii_digit() {
                let name = formula[i..k].to_string();
                let a0 = k + 1;
                if let Some((len, area)) = match_area(&b[a0..]) {
                    out.push(Tok::Ref(RefTok {
                        start: i,
                        end: a0 + len,
                        area_start: a0,
                        sheet: Some(name),
                        multi_or_external: multi,
                        area,
                    }));
                    i = a0 + len;
                    continue;
                }
                // Sheet-scoped name: skip it.
                let mut m = a0;
                while m < b.len() && (is_ident(b[m]) || b[m] == b'$') {
                    m += 1;
                }
                i = m.max(a0);
                continue;
            }
            // Bare area?
            if let Some((len, area)) = match_area(&b[i..]) {
                out.push(Tok::Ref(RefTok {
                    start: i,
                    end: i + len,
                    area_start: i,
                    sheet: None,
                    multi_or_external: false,
                    area,
                }));
                i += len;
                continue;
            }
            let word = &formula[i..j];
            if b[i].is_ascii_digit() || word.contains('$') {
                i = j;
                continue;
            }
            if b.get(j) == Some(&b'(') {
                out.push(Tok::Func { start: i, end: j, name: word.to_ascii_uppercase() });
            } else if b.get(j) == Some(&b'[') {
                let e = skip_brackets(b, j);
                out.push(Tok::Struct(StructTok { start: i, end: e, table: Some(word.to_string()), body: (j, e) }));
                i = e;
                continue;
            } else {
                out.push(Tok::Name { start: i, end: j, name: word.to_string() });
            }
            i = j;
            continue;
        }
        if c.is_ascii_digit() && !prev_ok {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            // Row range 1:3, or a number literal.
            if let Some((len, area)) = match_area(&b[i..]) {
                if area.kind == AreaKind::Rows {
                    out.push(Tok::Ref(RefTok {
                        start: i,
                        end: i + len,
                        area_start: i,
                        sheet: None,
                        multi_or_external: false,
                        area,
                    }));
                    i += len;
                    continue;
                }
            }
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'.') {
                // Exponent sign: 1E+3
                if (b[j] == b'E' || b[j] == b'e') && matches!(b.get(j + 1), Some(b'+') | Some(b'-')) {
                    j += 2;
                    continue;
                }
                j += 1;
            }
            i = j.max(i + 1);
            continue;
        }
        i += 1;
    }
    out
}

/// All A1 references in the formula.
pub fn refs(formula: &str) -> Vec<RefTok> {
    scan(formula)
        .into_iter()
        .filter_map(|t| match t {
            Tok::Ref(r) => Some(r),
            _ => None,
        })
        .collect()
}

/// Upper-cased function names used in the formula (`_xlfn.`/`_xlws.` prefixes stripped).
pub fn functions(formula: &str) -> Vec<String> {
    scan(formula)
        .into_iter()
        .filter_map(|t| match t {
            Tok::Func { name, .. } => {
                let n = name.trim_start_matches("_XLFN.").trim_start_matches("_XLWS.").to_string();
                Some(n)
            }
            _ => None,
        })
        .collect()
}

/// Rewrite references: `f` returns replacement text for the area part (after
/// the sheet prefix), or `None` to keep it. A replacement of `#REF!` replaces
/// the whole reference including its sheet prefix, as Excel does.
pub fn rewrite_refs(formula: &str, mut f: impl FnMut(&RefTok) -> Option<String>) -> String {
    let toks = refs(formula);
    if toks.is_empty() {
        return formula.to_string();
    }
    let mut out = String::with_capacity(formula.len() + 8);
    let mut last = 0;
    for t in &toks {
        if let Some(rep) = f(t) {
            if rep == "#REF!" {
                out.push_str(&formula[last..t.start]);
                if let Some(s) = &t.sheet {
                    out.push_str(&formula[t.start..t.area_start]);
                    let _ = s;
                }
                out.push_str("#REF!");
            } else {
                out.push_str(&formula[last..t.area_start]);
                out.push_str(&rep);
            }
            last = t.end;
        }
    }
    out.push_str(&formula[last..]);
    out
}

/// Rename sheet `old` to `new` in every sheet prefix of a formula: `Old!A1`,
/// `'Old'!A1`, 3-D prefixes (`Old:Other!A1`), sheet-scoped names (`Old!Name`)
/// and `Old!#REF!`. Text inside string literals and external references
/// (`[1]Old!A1`) are left alone. Returns None if nothing changed.
pub fn rename_sheet(formula: &str, old: &str, new: &str) -> Option<String> {
    let b = formula.as_bytes();
    let mut out = String::new();
    let mut last = 0;
    let mut i = 0;
    let mut changed = false;
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            i = skip_quoted(b, i);
            continue;
        }
        let prev_ok = i == 0 || !(is_ident(b[i - 1]) || b[i - 1] == b']' || b[i - 1] == b'\'');
        if c == b'\'' {
            let q_end = skip_quoted(b, i);
            if b.get(q_end) == Some(&b'!') && q_end >= i + 2 {
                let inner = formula[i + 1..q_end - 1].replace("''", "'");
                if !inner.starts_with('[') {
                    if let Some(rep) = rename_prefix(&inner, old, new) {
                        out.push_str(&formula[last..i]);
                        out.push_str(&rep);
                        last = q_end;
                        changed = true;
                    }
                }
            }
            i = q_end;
            continue;
        }
        if c == b'[' {
            let e = skip_brackets(b, i);
            let inner = &b[i + 1..e.saturating_sub(1).max(i + 1)];
            let mut j = e;
            if !inner.is_empty() && inner.iter().all(|x| x.is_ascii_digit()) && prev_ok {
                // External workbook: skip its sheet name too.
                while j < b.len() && (is_ident(b[j]) || b[j] == b':') {
                    j += 1;
                }
            }
            i = j.max(i + 1);
            continue;
        }
        if prev_ok && is_ident(c) && c != b'.' {
            let mut j = i;
            while j < b.len() && is_ident(b[j]) {
                j += 1;
            }
            let mut k = j;
            if b.get(k) == Some(&b':') {
                let mut m = k + 1;
                while m < b.len() && is_ident(b[m]) {
                    m += 1;
                }
                if m > k + 1 && b.get(m) == Some(&b'!') {
                    k = m;
                }
            }
            if b.get(k) == Some(&b'!') {
                if let Some(rep) = rename_prefix(&formula[i..k], old, new) {
                    out.push_str(&formula[last..i]);
                    out.push_str(&rep);
                    last = k;
                    changed = true;
                }
                i = k + 1;
                continue;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    if !changed {
        return None;
    }
    out.push_str(&formula[last..]);
    Some(out)
}

/// A sheet prefix (unquoted text before `!`, possibly `A:B`) with `old`
/// replaced by `new`, quoted as needed; None if `old` is not in it.
fn rename_prefix(prefix: &str, old: &str, new: &str) -> Option<String> {
    let parts: Vec<&str> = match prefix.split_once(':') {
        Some((a, z)) if !a.is_empty() && !z.is_empty() => vec![a, z],
        _ => vec![prefix],
    };
    let lo = old.to_lowercase();
    if !parts.iter().any(|p| p.to_lowercase() == lo) {
        return None;
    }
    let mapped: Vec<String> =
        parts.iter().map(|p| if p.to_lowercase() == lo { new.to_string() } else { p.to_string() }).collect();
    let plain = mapped.iter().all(|p| crate::sheets::quote_sheet_name(p) == *p);
    let joined = mapped.join(":");
    Some(if plain { joined } else { format!("'{}'", joined.replace('\'', "''")) })
}

/// Does `formula` mention sheet `name` inside a string literal (as in
/// `INDIRECT("Old!A1")`)? Excel does not update those on rename.
pub fn mentions_sheet_in_text(formula: &str, name: &str) -> bool {
    let b = formula.as_bytes();
    let lo = name.to_lowercase();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            let e = skip_quoted(b, i);
            let lit = formula[i + 1..e.saturating_sub(1).max(i + 1)].to_lowercase();
            if lit.contains(&format!("{lo}!")) || lit.contains(&format!("'{lo}'!")) {
                return true;
            }
            i = e;
            continue;
        }
        i += 1;
    }
    false
}

/// Escape a column name for use inside structured-reference brackets.
pub fn escape_struct_col(name: &str) -> String {
    let mut s = String::with_capacity(name.len());
    for ch in name.chars() {
        if matches!(ch, '[' | ']' | '#' | '\'') {
            s.push('\'');
        }
        s.push(ch);
    }
    s
}

fn unescape_struct_col(raw: &str) -> String {
    let mut s = String::with_capacity(raw.len());
    let mut it = raw.chars();
    while let Some(c) = it.next() {
        if c == '\'' {
            if let Some(n) = it.next() {
                s.push(n);
            }
        } else {
            s.push(c);
        }
    }
    s
}

/// Rename a table column inside structured references. `in_table` tells
/// whether the formula sits inside the table (so unqualified `[Col]` refers to
/// it). Returns `None` when nothing changed.
pub fn rename_struct_column(formula: &str, table: &str, old: &str, new: &str, in_table: bool) -> Option<String> {
    let toks: Vec<StructTok> = scan(formula)
        .into_iter()
        .filter_map(|t| match t {
            Tok::Struct(s) => Some(s),
            _ => None,
        })
        .filter(|s| match &s.table {
            Some(t) => t.eq_ignore_ascii_case(table),
            None => in_table,
        })
        .collect();
    if toks.is_empty() {
        return None;
    }
    let b = formula.as_bytes();
    let new_esc = escape_struct_col(new);
    let mut out = String::with_capacity(formula.len() + 16);
    let mut last = 0;
    let mut changed = false;
    for t in toks {
        let (bs, be) = t.body;
        // Walk innermost [..] groups (those with no nested '[').
        let mut i = bs;
        while i < be {
            if b[i] == b'\'' {
                i += 2;
                continue;
            }
            if b[i] == b'[' {
                // Find matching close for an innermost group.
                let mut j = i + 1;
                let mut nested = false;
                while j < be && b[j] != b']' {
                    if b[j] == b'\'' {
                        j += 2;
                        continue;
                    }
                    if b[j] == b'[' {
                        nested = true;
                        break;
                    }
                    j += 1;
                }
                if nested {
                    i += 1;
                    continue;
                }
                let raw = &formula[i + 1..j.min(be)];
                let raw_trim = raw.trim_start_matches('@').trim();
                if !raw_trim.starts_with('#') && unescape_struct_col(raw_trim).eq_ignore_ascii_case(old) {
                    out.push_str(&formula[last..i + 1]);
                    if raw.starts_with('@') {
                        // `[@Col]` short form: write `[@[New]]` when escaping is needed.
                        if new_esc != new || new.contains(' ') {
                            out.push_str(&format!("@[{new_esc}]"));
                        } else {
                            out.push('@');
                            out.push_str(&new_esc);
                        }
                    } else {
                        out.push_str(&new_esc);
                    }
                    last = j;
                    changed = true;
                }
                i = j + 1;
                continue;
            }
            i += 1;
        }
    }
    if !changed {
        return None;
    }
    out.push_str(&formula[last..]);
    Some(out)
}

/// Rows/columns inserted (`count > 0`) or deleted (`count < 0`) at `at` (1-based).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shift {
    /// true: rows; false: columns.
    pub rows: bool,
    pub at: u32,
    pub count: i64,
}

impl Shift {
    /// New position of a single row/column index, or None if deleted.
    pub fn map(&self, v: u32) -> Option<u32> {
        if self.count >= 0 {
            if v >= self.at {
                Some((v as i64 + self.count) as u32)
            } else {
                Some(v)
            }
        } else {
            let n = (-self.count) as u32;
            if v < self.at {
                Some(v)
            } else if v < self.at + n {
                None
            } else {
                Some(v - n)
            }
        }
    }

    fn max(&self) -> u32 {
        if self.rows {
            MAX_ROW
        } else {
            MAX_COL
        }
    }

    /// Map an interval [a, b]. Returns None when it is deleted entirely or
    /// would be pushed off the sheet.
    pub fn map_span(&self, a: u32, b: u32) -> Option<(u32, u32)> {
        if self.count >= 0 {
            let na = self.map(a)?;
            if na > self.max() {
                return None;
            }
            // A span that reaches the last row/column keeps reaching it.
            let nb = self.map(b)?.min(self.max());
            Some((na, nb))
        } else {
            let n = (-self.count) as u32;
            let del_last = self.at + n - 1;
            if a >= self.at && b <= del_last {
                return None;
            }
            let na = if a < self.at {
                a
            } else if a <= del_last {
                self.at
            } else {
                a - n
            };
            // A span reaching the last row/column keeps reaching it.
            let nb = if b < self.at || b == self.max() {
                b
            } else if b <= del_last {
                self.at - 1
            } else {
                b - n
            };
            Some((na, nb))
        }
    }

    /// Map an area. Full-column areas are untouched by row shifts (and vice versa).
    pub fn map_area(&self, a: &Area) -> Option<Area> {
        let mut out = *a;
        if self.rows {
            if a.kind == AreaKind::Cols {
                return Some(out);
            }
            if a.kind == AreaKind::Cell {
                let r = self.map(a.r1)?;
                if r > MAX_ROW {
                    return None;
                }
                out.r1 = r;
                out.r2 = r;
            } else {
                let (x, y) = self.map_span(a.r1, a.r2)?;
                out.r1 = x;
                out.r2 = y;
            }
        } else {
            if a.kind == AreaKind::Rows {
                return Some(out);
            }
            if a.kind == AreaKind::Cell {
                let c = self.map(a.c1)?;
                if c > MAX_COL {
                    return None;
                }
                out.c1 = c;
                out.c2 = c;
            } else {
                let (x, y) = self.map_span(a.c1, a.c2)?;
                out.c1 = x;
                out.c2 = y;
            }
        }
        Some(out)
    }
}

/// Shift references that point at sheet `target` (`own_sheet` is the sheet
/// the formula lives on; unqualified references belong to it). Returns the
/// rewritten formula, or None if nothing changed.
pub fn shift_refs(formula: &str, own_sheet: Option<&str>, target: &str, s: Shift) -> Option<String> {
    let mut changed = false;
    let out = rewrite_refs(formula, |t| {
        if t.multi_or_external {
            return None;
        }
        let sheet = t.sheet.as_deref().or(own_sheet)?;
        if !sheet.eq_ignore_ascii_case(target) {
            return None;
        }
        match s.map_area(&t.area) {
            Some(a) if a == t.area => None,
            Some(a) => {
                changed = true;
                Some(a.to_text())
            }
            None => {
                changed = true;
                Some("#REF!".into())
            }
        }
    });
    changed.then_some(out)
}

/// Map a space-separated `sqref` list (`A1:B2 D4`). Areas that are deleted
/// entirely are dropped; returns None if nothing remains.
pub fn shift_sqref(sqref: &str, s: Shift) -> Option<String> {
    let mut parts = vec![];
    for p in sqref.split_whitespace() {
        match match_area(p.as_bytes()) {
            Some((len, a)) if len == p.len() => {
                if let Some(n) = s.map_area(&a) {
                    parts.push(n.to_text());
                }
            }
            _ => parts.push(p.to_string()),
        }
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// Parse a plain area (`A1`, `A1:B2`, `A:B`, `1:2`), `$` allowed.
pub fn parse_area(s: &str) -> Option<Area> {
    match match_area(s.as_bytes()) {
        Some((len, a)) if len == s.len() => Some(a),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(rows: bool, at: u32, count: i64) -> Shift {
        Shift { rows, at, count }
    }

    #[test]
    fn scans_refs_with_sheets() {
        let r = refs("SUM(Sheet2!A1:B3)+'My Sheet'!$C$4+D5+[1]Ext!A1+Sheet1:Sheet3!A1");
        assert_eq!(r.len(), 5);
        assert_eq!(r[0].sheet.as_deref(), Some("Sheet2"));
        assert_eq!(r[0].area.kind, AreaKind::Range);
        assert_eq!(r[1].sheet.as_deref(), Some("My Sheet"));
        assert!(r[1].area.abs_r1 && r[1].area.abs_c1);
        assert_eq!(r[2].sheet, None);
        assert!(r[3].multi_or_external);
        assert!(r[4].multi_or_external);
    }

    #[test]
    fn skips_strings_functions_and_names() {
        let r = refs("IF(\"A1\"=B2,LOG10(C3),TaxRate)+Table1[Col A1]+1.5E+3");
        assert_eq!(r.len(), 2, "{r:?}");
        assert_eq!(functions("_xlfn.XLOOKUP(A1,B:B,C:C)+sum(1)"), vec!["XLOOKUP", "SUM"]);
        let toks = scan("Sales[Amount]+[@Qty]");
        assert!(matches!(&toks[0], Tok::Struct(s) if s.table.as_deref() == Some("Sales")));
        assert!(matches!(&toks[1], Tok::Struct(s) if s.table.is_none()));
    }

    #[test]
    fn row_and_col_ranges() {
        let r = refs("SUM(A:A)+SUM(3:5)+SUM($B:$C)");
        assert_eq!(
            r.iter().map(|x| x.area.kind).collect::<Vec<_>>(),
            vec![AreaKind::Cols, AreaKind::Rows, AreaKind::Cols]
        );
    }

    #[test]
    fn insert_rows_shifts_like_excel() {
        let s = sh(true, 5, 1);
        assert_eq!(shift_refs("SUM(A2:A10)", Some("S"), "S", s).unwrap(), "SUM(A2:A11)");
        assert_eq!(shift_refs("A4+A5+$B$6", Some("S"), "S", s).unwrap(), "A4+A6+$B$7");
        assert_eq!(shift_refs("SUM(A2:A4)", Some("S"), "S", s), None);
        assert_eq!(shift_refs("S!A9+Other!A9", Some("X"), "S", s).unwrap(), "S!A10+Other!A9");
        assert_eq!(shift_refs("'S'!$A$1:$I$19", None, "s", sh(true, 19, 1)).unwrap(), "'S'!$A$1:$I$20");
        assert_eq!(shift_refs("SUM(A:A)", Some("S"), "S", s), None);
        assert_eq!(shift_refs("SUM(4:6)", Some("S"), "S", s).unwrap(), "SUM(4:7)");
    }

    #[test]
    fn delete_rows() {
        let s = sh(true, 5, -2); // delete rows 5-6
        assert_eq!(shift_refs("A5", Some("S"), "S", s).unwrap(), "#REF!");
        assert_eq!(shift_refs("Data!A5", Some("X"), "Data", s).unwrap(), "Data!#REF!");
        assert_eq!(shift_refs("SUM(A2:A10)", Some("S"), "S", s).unwrap(), "SUM(A2:A8)");
        assert_eq!(shift_refs("SUM(A5:A10)", Some("S"), "S", s).unwrap(), "SUM(A5:A8)");
        assert_eq!(shift_refs("SUM(A2:A6)", Some("S"), "S", s).unwrap(), "SUM(A2:A4)");
        assert_eq!(shift_refs("SUM(A5:B6)", Some("S"), "S", s).unwrap(), "SUM(#REF!)");
        assert_eq!(shift_sqref("A5:A6 B2:B9 C5", s).unwrap(), "B2:B7");
    }

    #[test]
    fn insert_cols() {
        let s = sh(false, 2, 1);
        assert_eq!(shift_refs("A1+B1+SUM(A:C)+SUM(1:1)", Some("S"), "S", s).unwrap(), "A1+C1+SUM(A:D)+SUM(1:1)");
    }

    #[test]
    fn renames_struct_columns() {
        assert_eq!(
            rename_struct_column(
                "SUBTOTAL(109,BigCity[Population])",
                "BigCity",
                "Population",
                "Population 2015",
                false
            )
            .unwrap(),
            "SUBTOTAL(109,BigCity[Population 2015])"
        );
        assert_eq!(
            rename_struct_column("T[[#This Row],[Qty]]*[@Qty]+U[Qty]", "t", "qty", "Units", true).unwrap(),
            "T[[#This Row],[Units]]*[@Units]+U[Qty]"
        );
        assert_eq!(rename_struct_column("[@Qty]", "T", "Qty", "Unit #", true).unwrap(), "[@[Unit '#]]");
        assert_eq!(
            rename_struct_column("SUM(T[[Qty]:[Price]])", "T", "Price", "P", false).unwrap(),
            "SUM(T[[Qty]:[P]])"
        );
        assert_eq!(rename_struct_column("T[Other]", "T", "Qty", "X", false), None);
    }
}
