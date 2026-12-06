//! Formula text utilities: relative-reference shifting, used to expand a shared
//! formula into standalone formulas when its master cell is overwritten.

use crate::cellref::{col_to_letters, MAX_COL, MAX_ROW};

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'.' || c == b'\\' || c >= 0x80
}

/// Shift every relative A1 reference in `formula` by (`drow`, `dcol`), the way
/// Excel does when it fills a formula from one cell to another. Absolute parts
/// (`$A`, `$1`) stay put. References that move off the sheet become `#REF!`.
pub fn shift_formula(formula: &str, drow: i64, dcol: i64) -> String {
    if drow == 0 && dcol == 0 {
        return formula.to_string();
    }
    let b = formula.as_bytes();
    let mut out = String::with_capacity(formula.len() + 8);
    let mut i = 0;
    let mut last = 0;
    while i < b.len() {
        let c = b[i];
        // Skip string literals and quoted sheet names; skip bracketed parts
        // (structured references and external-workbook indices).
        if c == b'"' || c == b'\'' {
            i += 1;
            while i < b.len() {
                if b[i] == c {
                    if i + 1 < b.len() && b[i + 1] == c {
                        i += 2;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if c == b'[' {
            let mut depth = 0;
            while i < b.len() {
                if b[i] == b'[' {
                    depth += 1;
                } else if b[i] == b']' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        let prev_ok = i == 0 || !is_ident(b[i - 1]);
        if prev_ok && (c == b'$' || c.is_ascii_alphanumeric()) {
            if let Some((len, rep)) = match_ref(&b[i..], drow, dcol) {
                out.push_str(&formula[last..i]);
                out.push_str(&rep);
                i += len;
                last = i;
                continue;
            }
            // Not a reference: skip the whole identifier/number.
            while i < b.len() && (is_ident(b[i]) || b[i] == b'$') {
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    out.push_str(&formula[last..]);
    out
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
        Some(&c) => !(is_ident(c) || c == b'(' || c == b'$' || c == b'!'),
    }
}

fn shift(p: &Part, d: i64, max: u32) -> Option<u32> {
    if p.abs {
        return Some(p.val);
    }
    let v = p.val as i64 + d;
    if v < 1 || v > max as i64 {
        None
    } else {
        Some(v as u32)
    }
}

fn fmt_col(abs: bool, v: u32) -> String {
    format!("{}{}", if abs { "$" } else { "" }, col_to_letters(v))
}
fn fmt_row(abs: bool, v: u32) -> String {
    format!("{}{}", if abs { "$" } else { "" }, v)
}

/// Try to match a cell reference (`A1`), column range (`A:C`) or row range
/// (`1:3`) at the start of `b`. Returns (bytes consumed, replacement text).
fn match_ref(b: &[u8], drow: i64, dcol: i64) -> Option<(usize, String)> {
    // Cell reference.
    if let Some(c) = letters(b) {
        if let Some(r) = digits(&b[c.len..]) {
            let len = c.len + r.len;
            if end_ok(&b[len..]) {
                return Some(match (shift(&c, dcol, MAX_COL), shift(&r, drow, MAX_ROW)) {
                    (Some(cv), Some(rv)) => (len, format!("{}{}", fmt_col(c.abs, cv), fmt_row(r.abs, rv))),
                    _ => (len, "#REF!".into()),
                });
            }
            return None;
        }
        // Column range A:C
        if b.get(c.len) == Some(&b':') {
            if let Some(c2) = letters(&b[c.len + 1..]) {
                let len = c.len + 1 + c2.len;
                if end_ok(&b[len..]) {
                    return Some(match (shift(&c, dcol, MAX_COL), shift(&c2, dcol, MAX_COL)) {
                        (Some(a), Some(z)) => (len, format!("{}:{}", fmt_col(c.abs, a), fmt_col(c2.abs, z))),
                        _ => (len, "#REF!".into()),
                    });
                }
            }
        }
        return None;
    }
    // Row range 1:3
    if let Some(r) = digits(b) {
        if b.get(r.len) == Some(&b':') {
            if let Some(r2) = digits(&b[r.len + 1..]) {
                let len = r.len + 1 + r2.len;
                if end_ok(&b[len..]) {
                    return Some(match (shift(&r, drow, MAX_ROW), shift(&r2, drow, MAX_ROW)) {
                        (Some(a), Some(z)) => (len, format!("{}:{}", fmt_row(r.abs, a), fmt_row(r2.abs, z))),
                        _ => (len, "#REF!".into()),
                    });
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::shift_formula as s;
    #[test]
    fn shifts_relative_refs() {
        assert_eq!(s("A1+B2", 1, 0), "A2+B3");
        assert_eq!(s("$A1+B$2+$C$3", 2, 1), "$A3+C$2+$C$3");
        assert_eq!(s("SUM(A1:A10)*2", 0, 2), "SUM(C1:C10)*2");
        assert_eq!(s("Sheet2!A1+'My Sheet'!B1", 1, 0), "Sheet2!A2+'My Sheet'!B2");
        assert_eq!(s("\"A1\"&A1", 1, 0), "\"A1\"&A2");
        assert_eq!(s("LOG10(A1)", 1, 0), "LOG10(A2)");
        assert_eq!(s("Table1[Col A1]+A1", 1, 0), "Table1[Col A1]+A2");
        assert_eq!(s("SUM(A:A)+SUM(1:1)", 1, 1), "SUM(B:B)+SUM(2:2)");
        assert_eq!(s("A1", -1, 0), "#REF!");
        assert_eq!(s("ATAN2(1,2)+TAXES2020", 1, 1), "ATAN2(1,2)+TAXES2020");
        assert_eq!(s("1.5E+3+A1", 1, 0), "1.5E+3+A2");
    }
}

/// Functions added to Excel after the 2007 file format. In a file they must be
/// written with the `_xlfn.` prefix (FILTER and SORT also `_xlws.`); without it
/// Excel and LibreOffice show `#NAME?`.
const XLFN: &[&str] = &[
    "ACOT",
    "ACOTH",
    "AGGREGATE",
    "ARABIC",
    "ARRAYTOTEXT",
    "BASE",
    "BETA.DIST",
    "BETA.INV",
    "BINOM.DIST",
    "BINOM.DIST.RANGE",
    "BINOM.INV",
    "BITAND",
    "BITLSHIFT",
    "BITOR",
    "BITRSHIFT",
    "BITXOR",
    "BYCOL",
    "BYROW",
    "CEILING.MATH",
    "CEILING.PRECISE",
    "CHISQ.DIST",
    "CHISQ.DIST.RT",
    "CHISQ.INV",
    "CHISQ.INV.RT",
    "CHISQ.TEST",
    "CHOOSECOLS",
    "CHOOSEROWS",
    "COMBINA",
    "CONCAT",
    "CONFIDENCE.NORM",
    "CONFIDENCE.T",
    "COT",
    "COTH",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "CSC",
    "CSCH",
    "DAYS",
    "DECIMAL",
    "DROP",
    "ECMA.CEILING",
    "ERF.PRECISE",
    "ERFC.PRECISE",
    "EXPAND",
    "EXPON.DIST",
    "F.DIST",
    "F.DIST.RT",
    "F.INV",
    "F.INV.RT",
    "F.TEST",
    "FIELDVALUE",
    "FILTERXML",
    "FLOOR.MATH",
    "FLOOR.PRECISE",
    "FORECAST.ETS",
    "FORECAST.ETS.CONFINT",
    "FORECAST.ETS.SEASONALITY",
    "FORECAST.ETS.STAT",
    "FORECAST.LINEAR",
    "FORMULATEXT",
    "GAMMA",
    "GAMMA.DIST",
    "GAMMA.INV",
    "GAMMALN.PRECISE",
    "GAUSS",
    "GROUPBY",
    "HSTACK",
    "HYPGEOM.DIST",
    "IFNA",
    "IFS",
    "IMAGE",
    "IMCOSH",
    "IMCOT",
    "IMCSC",
    "IMCSCH",
    "IMSEC",
    "IMSECH",
    "IMSINH",
    "IMTAN",
    "ISFORMULA",
    "ISO.CEILING",
    "ISOMITTED",
    "ISOWEEKNUM",
    "LAMBDA",
    "LET",
    "LOGNORM.DIST",
    "LOGNORM.INV",
    "MAKEARRAY",
    "MAP",
    "MAXIFS",
    "MINIFS",
    "MODE.MULT",
    "MODE.SNGL",
    "MUNIT",
    "NEGBINOM.DIST",
    "NETWORKDAYS.INTL",
    "NORM.DIST",
    "NORM.INV",
    "NORM.S.DIST",
    "NORM.S.INV",
    "NUMBERVALUE",
    "PDURATION",
    "PERCENTILE.EXC",
    "PERCENTILE.INC",
    "PERCENTOF",
    "PERCENTRANK.EXC",
    "PERCENTRANK.INC",
    "PERMUTATIONA",
    "PHI",
    "PIVOTBY",
    "POISSON.DIST",
    "QUARTILE.EXC",
    "QUARTILE.INC",
    "QUERYSTRING",
    "RANDARRAY",
    "RANK.AVG",
    "RANK.EQ",
    "REDUCE",
    "REGEXEXTRACT",
    "REGEXREPLACE",
    "REGEXTEST",
    "RRI",
    "SCAN",
    "SEC",
    "SECH",
    "SEQUENCE",
    "SHEET",
    "SHEETS",
    "SKEW.P",
    "SORTBY",
    "STDEV.P",
    "STDEV.S",
    "SWITCH",
    "T.DIST",
    "T.DIST.2T",
    "T.DIST.RT",
    "T.INV",
    "T.INV.2T",
    "T.TEST",
    "TAKE",
    "TEXTAFTER",
    "TEXTBEFORE",
    "TEXTJOIN",
    "TEXTSPLIT",
    "TOCOL",
    "TOROW",
    "TRIMRANGE",
    "UNICHAR",
    "UNICODE",
    "UNIQUE",
    "VALUETOTEXT",
    "VAR.P",
    "VAR.S",
    "VSTACK",
    "WEBSERVICE",
    "WEIBULL.DIST",
    "WORKDAY.INTL",
    "WRAPCOLS",
    "WRAPROWS",
    "XLOOKUP",
    "XMATCH",
    "XOR",
    "Z.TEST",
];
const XLWS: &[&str] = &["FILTER", "SORT"];

/// Formula text as it must be stored in a file: newer functions get their
/// `_xlfn.` / `_xlfn._xlws.` prefix. Already-prefixed names are left alone.
pub fn to_file_formula(formula: &str) -> String {
    let mut out = String::with_capacity(formula.len() + 8);
    let mut last = 0;
    for t in crate::refs::scan(formula) {
        if let crate::refs::Tok::Func { start, name, .. } = t {
            if name.starts_with("_XL") || (start > 0 && formula.as_bytes()[start - 1] == b'.') {
                continue;
            }
            let prefix = if XLWS.contains(&name.as_str()) {
                "_xlfn._xlws."
            } else if XLFN.binary_search(&name.as_str()).is_ok() {
                "_xlfn."
            } else {
                continue;
            };
            out.push_str(&formula[last..start]);
            out.push_str(prefix);
            last = start;
        }
    }
    out.push_str(&formula[last..]);
    out
}

#[cfg(test)]
mod xlfn_tests {
    use super::*;
    #[test]
    fn prefixes_new_functions() {
        assert!(XLFN.windows(2).all(|w| w[0] < w[1]), "XLFN must stay sorted");
        assert_eq!(to_file_formula("MAXIFS(C:C,B:B,B4)+SUM(A1)"), "_xlfn.MAXIFS(C:C,B:B,B4)+SUM(A1)");
        assert_eq!(to_file_formula("xlookup(A1,B:B,C:C)"), "_xlfn.xlookup(A1,B:B,C:C)");
        assert_eq!(to_file_formula("_xlfn.IFS(A1,1)"), "_xlfn.IFS(A1,1)");
        assert_eq!(to_file_formula("SORT(FILTER(A:A,B:B>1))"), "_xlfn._xlws.SORT(_xlfn._xlws.FILTER(A:A,B:B>1))");
        assert_eq!(to_file_formula("\"MAXIFS(\"&A1"), "\"MAXIFS(\"&A1");
        assert_eq!(to_file_formula("STDEV.S(A1:A9)"), "_xlfn.STDEV.S(A1:A9)");
    }
}
