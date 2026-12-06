//! CSV import and export.
//!
//! Import: RFC 4180 parsing (quoted fields, embedded newlines, `""`), encoding
//! detection (BOM, UTF-8, UTF-16, else Windows-1252) and delimiter detection
//! (`,` `;` tab `|`). Values are typed per cell, conservatively: numbers,
//! TRUE/FALSE, ISO dates and percentages become values; everything else stays
//! text. Nothing ever becomes a formula: a field starting with `=`, `+`, `-` or
//! `@` that is not a number is written as text (no CSV injection).
//!
//! Export: cached values of a sheet or range (dates as ISO, numbers in full
//! precision, errors as their text), UTF-8, optional BOM for Excel.

use crate::util::{err, quote_sheet, E, R};
use serde_json::{json, Value};
use xle_core::{CellRef, CellValue, Range, Workbook};

/// Excel's limits.
const MAX_ROWS: usize = 1_048_576;
const MAX_COLS: usize = 16_384;
const MAX_TEXT: usize = 32_767;

#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    /// `,` `;` `\t` `|`, or None to detect.
    pub delimiter: Option<char>,
    /// `utf-8`, `utf-16`, `latin1`/`cp1252`, or None to detect.
    pub encoding: Option<String>,
    /// Decimal separator `,` (European CSV: `1 234,5`); `Some(false)` for `.`;
    /// None: detected from the file (a decimal comma when some fields read as
    /// numbers only with one, and none only with a decimal point).
    pub decimal_comma: Option<bool>,
    /// Keep every field as text.
    pub no_types: bool,
    /// Format row 1 as a header: bold, bottom border, frozen, columns autofit.
    pub header: bool,
}

/// Decode bytes to text. Returns (text, encoding name).
pub fn decode(bytes: &[u8], want: Option<&str>) -> R<(String, String)> {
    let w = want.map(|w| w.trim().to_ascii_lowercase().replace('_', "-"));
    let utf16 = |b: &[u8], le: bool| -> R<String> {
        let units: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
            .collect();
        String::from_utf16(&units).map_err(|_| E("the file is not valid UTF-16".into()))
    };
    match w.as_deref() {
        Some("utf-8" | "utf8") => {
            let b = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            return String::from_utf8(b.to_vec()).map(|s| (s, "utf-8".into())).map_err(|e| {
                E(format!("the file is not valid UTF-8 (byte {}); try --encoding latin1", e.utf8_error().valid_up_to()))
            });
        }
        Some("utf-16" | "utf16" | "utf-16le" | "utf16le") => {
            let b = bytes.strip_prefix(b"\xFF\xFE").unwrap_or(bytes);
            return Ok((utf16(b, true)?, "utf-16le".into()));
        }
        Some("utf-16be" | "utf16be") => {
            let b = bytes.strip_prefix(b"\xFE\xFF").unwrap_or(bytes);
            return Ok((utf16(b, false)?, "utf-16be".into()));
        }
        Some("latin1" | "latin-1" | "iso-8859-1" | "cp1252" | "windows-1252" | "ansi") => {
            return Ok((cp1252(bytes), "windows-1252".into()));
        }
        Some(other) => return err(format!("encoding {other:?}: use utf-8, utf-16, utf-16be or latin1 (windows-1252)")),
        None => {}
    }
    if let Some(b) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return Ok((String::from_utf8_lossy(b).into_owned(), "utf-8 (BOM)".into()));
    }
    if let Some(b) = bytes.strip_prefix(b"\xFF\xFE") {
        return Ok((utf16(b, true)?, "utf-16le (BOM)".into()));
    }
    if let Some(b) = bytes.strip_prefix(b"\xFE\xFF") {
        return Ok((utf16(b, false)?, "utf-16be (BOM)".into()));
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Ok((s.to_string(), "utf-8".into()));
    }
    // UTF-16 without BOM: many zero bytes at odd (LE) or even (BE) positions.
    let n = bytes.len().min(4096);
    let zeros_odd = bytes[..n].iter().skip(1).step_by(2).filter(|b| **b == 0).count();
    let zeros_even = bytes[..n].iter().step_by(2).filter(|b| **b == 0).count();
    if n >= 4 && zeros_odd * 3 > n / 2 {
        return Ok((utf16(bytes, true)?, "utf-16le".into()));
    }
    if n >= 4 && zeros_even * 3 > n / 2 {
        return Ok((utf16(bytes, false)?, "utf-16be".into()));
    }
    Ok((cp1252(bytes), "windows-1252 (not UTF-8)".into()))
}

/// Windows-1252 (a superset of Latin-1 for printable characters).
fn cp1252(b: &[u8]) -> String {
    const HI: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
    ];
    b.iter().map(|&c| if (0x80..0xA0).contains(&c) { HI[(c - 0x80) as usize] } else { c as char }).collect()
}

/// Parse CSV text into rows of fields.
pub fn parse(text: &str, delim: char) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row: Vec<String> = vec![];
    let mut field = String::new();
    let mut quoted = false;
    let mut at_start = true;
    let mut chars = text.chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        any = true;
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if at_start => {
                quoted = true;
                at_start = false;
            }
            c if c == delim => {
                row.push(std::mem::take(&mut field));
                at_start = true;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                at_start = true;
                any = false;
            }
            _ => {
                field.push(c);
                at_start = false;
            }
        }
    }
    if any || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// Pick the delimiter that splits the first lines most consistently.
pub fn detect_delimiter(text: &str) -> char {
    let sample: String = text.chars().take(64 * 1024).collect();
    let mut best = (',', 0usize, false);
    for d in [',', ';', '\t', '|'] {
        let rows = parse(&sample, d);
        let rows: Vec<&Vec<String>> = rows.iter().take(50).collect();
        if rows.is_empty() {
            continue;
        }
        let n = rows[0].len();
        let consistent = rows.iter().take(rows.len().saturating_sub(1).max(1)).all(|r| r.len() == n);
        let better = (consistent && !best.2 && n > 1) || (consistent == best.2 && n > best.1);
        if n > 1 && better {
            best = (d, n, consistent);
        }
    }
    best.0
}

/// What a field becomes.
#[derive(Debug, Clone, PartialEq)]
pub enum Typed {
    Text(String),
    Number(f64),
    /// A number shown as a percentage (0.12 for "12%"), with its number format.
    Percent(f64, &'static str),
    Bool(bool),
    /// Excel serial plus number format.
    Date(f64, &'static str),
    Empty,
}

const SPACES: [char; 3] = [' ', '\u{a0}', '\u{202f}'];

fn parse_number(s: &str, decimal_comma: bool) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() || t.len() > 40 {
        return None;
    }
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    // Leading zeros are identifiers (007, 01234), not numbers.
    let int_part: &str = body.split(if decimal_comma { ',' } else { '.' }).next().unwrap_or("");
    if int_part.len() > 1 && int_part.starts_with('0') && int_part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (thousands, dec) = if decimal_comma { ('.', ',') } else { (',', '.') };
    let mut digits = 0usize;
    let mut norm = String::new();
    let int_end = body.find(dec).unwrap_or(body.len());
    // A space (also no-break / narrow no-break) between groups of three is a
    // thousands separator in both conventions: 1 234 567,5 / 1 234 567.5.
    let spaced;
    let int_s = if !body[..int_end].contains(thousands) && body[..int_end].contains(SPACES) {
        spaced = body[..int_end].replace(SPACES, &thousands.to_string());
        spaced.as_str()
    } else {
        &body[..int_end]
    };
    if int_s.contains(thousands) {
        // 1,234,567: groups of three after the first.
        let groups: Vec<&str> = int_s.split(thousands).collect();
        if groups[0].is_empty()
            || groups[0].len() > 3
            || groups[1..].iter().any(|g| g.len() != 3)
            || !groups.iter().all(|g| g.chars().all(|c| c.is_ascii_digit()))
        {
            return None;
        }
        norm.push_str(&groups.concat());
    } else {
        norm.push_str(int_s);
    }
    if int_end < body.len() {
        norm.push('.');
        norm.push_str(&body[int_end + 1..]);
    }
    for c in norm.chars() {
        match c {
            '0'..='9' => digits += 1,
            '.' | 'e' | 'E' | '+' | '-' => {}
            _ => return None,
        }
    }
    // More than 15 significant digits would be rounded by Excel (IDs, card numbers).
    if digits == 0 || (digits > 15 && !norm.contains(['e', 'E'])) {
        return None;
    }
    if !norm.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let v: f64 = norm.parse().ok()?;
    v.is_finite().then_some(if neg { -v } else { v })
}

fn parse_date(s: &str) -> Option<(f64, &'static str)> {
    let t = s.trim();
    let b = t.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' || !b[..4].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let serial = crate::util::iso_to_serial(t, false)?;
    // Reject impossible dates (2024-02-31) by converting back.
    let back = crate::util::serial_to_iso(serial.floor(), false)?;
    if back[..10] != t[..10] {
        return None;
    }
    Some((serial, if t.len() > 10 { "yyyy-mm-dd hh:mm:ss" } else { "yyyy-mm-dd" }))
}

/// Type one field.
pub fn type_field(s: &str, decimal_comma: bool) -> Typed {
    if s.is_empty() {
        return Typed::Empty;
    }
    let t = s.trim();
    if let Some(n) = parse_number(t, decimal_comma) {
        return Typed::Number(n);
    }
    if let Some(p) = t.strip_suffix('%') {
        if let Some(n) = parse_number(p, decimal_comma) {
            let has_dec = p.contains(if decimal_comma { ',' } else { '.' });
            return Typed::Percent(n / 100.0, if has_dec { "0.00%" } else { "0%" });
        }
    }
    match t.to_ascii_uppercase().as_str() {
        "TRUE" => return Typed::Bool(true),
        "FALSE" => return Typed::Bool(false),
        _ => {}
    }
    if let Some((d, f)) = parse_date(t) {
        return Typed::Date(d, f);
    }
    Typed::Text(s.to_string())
}

/// Write `rows` into `sheet` of `wb` starting at `at`. Returns counts for the report.
/// Is `s` digits with a leading zero (an identifier such as a postal code: 06000)?
fn leading_zero_id(s: &str) -> bool {
    let t = s.trim();
    t.len() > 1 && t.starts_with('0') && t.chars().all(|c| c.is_ascii_digit())
}

/// `dd/mm/yyyy` (or with `.` / `-`): the two leading numbers and the year.
fn slash_date(s: &str) -> Option<(u32, u32, u32)> {
    let t = s.trim();
    let sep = t.chars().find(|c| matches!(c, '/' | '.' | '-'))?;
    let p: Vec<&str> = t.split(sep).collect();
    if p.len() != 3
        || p[2].len() != 4
        || !(1..=2).contains(&p[0].len())
        || !(1..=2).contains(&p[1].len())
        || !p.iter().all(|x| x.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    Some((p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?))
}

/// Excel serial of a valid calendar date.
fn ymd_serial(y: u32, m: u32, d: u32) -> Option<f64> {
    let iso = format!("{y:04}-{m:02}-{d:02}");
    parse_date(&iso).map(|(v, _)| v)
}

/// Per-column typing that one field alone cannot decide: identifier columns
/// (some values have leading zeros) stay text throughout, and a column of
/// `nn/nn/yyyy` dates is read day-first or month-first when some value shows
/// which (15/03/2026). Returns notes for the report.
fn type_columns(grid: &mut [Vec<Typed>], rows: &[Vec<String>], header: bool) -> Vec<String> {
    let mut notes = vec![];
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let body = if header { 1 } else { 0 };
    let col_name = |ci: usize| {
        let l = xle_core::cellref::col_to_letters(ci as u32 + 1);
        match rows.first().and_then(|r| r.get(ci)).filter(|_| header).map(|h| h.trim()).filter(|h| !h.is_empty()) {
            Some(h) => format!("column {l} ({h})"),
            None => format!("column {l}"),
        }
    };
    for ci in 0..width {
        let field = |ri: usize| rows[ri].get(ci).map(String::as_str).unwrap_or("");
        // Identifiers.
        if let Some(example) = (body..rows.len()).map(field).find(|f| leading_zero_id(f)) {
            let mut n = 0;
            for (ri, row) in grid.iter_mut().enumerate().skip(body) {
                let f = field(ri);
                if matches!(row.get(ci), Some(Typed::Number(_))) && f.trim().chars().all(|c| c.is_ascii_digit()) {
                    row[ci] = Typed::Text(f.to_string());
                    n += 1;
                }
            }
            if n > 0 {
                notes.push(format!(
                    "{}: {n} number(s) kept as text like the rest of the column, which has identifiers with leading zeros ({})",
                    col_name(ci),
                    example.trim()
                ));
            }
        }
        // nn/nn/yyyy dates.
        let ds: Vec<(usize, (u32, u32, u32))> =
            (body..rows.len()).filter_map(|ri| slash_date(field(ri)).map(|d| (ri, d))).collect();
        if ds.is_empty() {
            continue;
        }
        let day_first = ds.iter().any(|(_, (a, _, _))| *a > 12);
        let month_first = ds.iter().any(|(_, (_, b, _))| *b > 12);
        let example = field(ds[0].0).trim().to_string();
        if day_first == month_first {
            notes.push(format!(
                "{}: {} date(s) like {example} kept as text: {}",
                col_name(ci),
                ds.len(),
                if day_first {
                    "the column mixes day-first and month-first dates"
                } else {
                    "no value shows whether the day or the month comes first"
                }
            ));
            continue;
        }
        let serials: Option<Vec<(usize, f64)>> = ds
            .iter()
            .map(|(ri, (a, b, y))| {
                let (d, m) = if day_first { (*a, *b) } else { (*b, *a) };
                ymd_serial(*y, m, d).map(|v| (*ri, v))
            })
            .collect();
        let Some(serials) = serials else {
            notes.push(format!("{}: dates like {example} kept as text: some are not valid dates", col_name(ci)));
            continue;
        };
        let fmt = if day_first { "dd/mm/yyyy" } else { "mm/dd/yyyy" };
        for (ri, v) in &serials {
            grid[*ri][ci] = Typed::Date(*v, fmt);
        }
        notes.push(format!(
            "{}: {} date(s) read {} ({example} is {}), shown as {fmt}",
            col_name(ci),
            serials.len(),
            if day_first { "day first" } else { "month first" },
            crate::util::serial_to_iso(serials[0].1, false).unwrap_or_default().get(..10).unwrap_or("")
        ));
    }
    notes
}

/// Detect a decimal comma: some fields are numbers only when read with one,
/// and none only with a decimal point.
fn detect_decimal_comma(rows: &[Vec<String>]) -> (bool, usize) {
    let (mut comma, mut point) = (0usize, 0usize);
    for f in rows.iter().flatten() {
        let t = f.trim();
        let t = t.strip_suffix('%').unwrap_or(t);
        if leading_zero_id(t) {
            continue;
        }
        match (parse_number(t, true).is_some(), parse_number(t, false).is_some()) {
            (true, false) => comma += 1,
            (false, true) if t.contains('.') || t.contains(',') => point += 1,
            _ => {}
        }
    }
    (comma > 0 && point == 0, comma)
}

fn write_rows(wb: &mut Workbook, sheet: &str, rows: &[Vec<String>], at: CellRef, o: &ImportOptions) -> R<Value> {
    let mut date_styles: std::collections::HashMap<&'static str, u32> = Default::default();
    let (mut numbers, mut texts, mut dates, mut bools, mut truncated, mut kept_text) = (0, 0, 0, 0, 0, 0);
    let mut width = 0usize;
    let decimal_comma = o.decimal_comma.unwrap_or(false);
    let mut grid: Vec<Vec<Typed>> = rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|f| {
                    if o.no_types {
                        if f.is_empty() {
                            Typed::Empty
                        } else {
                            Typed::Text(f.clone())
                        }
                    } else {
                        type_field(f, decimal_comma)
                    }
                })
                .collect()
        })
        .collect();
    let column_notes = if o.no_types { vec![] } else { type_columns(&mut grid, rows, o.header) };
    for (ri, typed) in grid.into_iter().enumerate() {
        width = width.max(typed.len());
        for (ci, ty) in typed.into_iter().enumerate() {
            let c = CellRef { row: at.row + ri as u32, col: at.col + ci as u32 };
            let a1 = c.to_a1();
            let mut fmt: Option<&'static str> = None;
            let v = match ty {
                Typed::Empty => continue,
                Typed::Number(n) => {
                    numbers += 1;
                    CellValue::Number(n)
                }
                Typed::Percent(n, f) => {
                    numbers += 1;
                    fmt = Some(f);
                    CellValue::Number(n)
                }
                Typed::Bool(b) => {
                    bools += 1;
                    CellValue::Bool(b)
                }
                Typed::Date(d, f) => {
                    dates += 1;
                    fmt = Some(f);
                    CellValue::Number(d)
                }
                Typed::Text(mut s) => {
                    texts += 1;
                    if s.starts_with(['=', '+', '-', '@']) {
                        kept_text += 1;
                    }
                    if s.chars().count() > MAX_TEXT {
                        s = s.chars().take(MAX_TEXT).collect();
                        truncated += 1;
                    }
                    CellValue::String(s)
                }
            };
            wb.set_value(sheet, &a1, v)?;
            if let Some(f) = fmt {
                let xf = match date_styles.get(f) {
                    Some(x) => *x,
                    None => {
                        let x = wb.derive_style(
                            0,
                            &xle_core::StyleChange { num_fmt: Some(f.into()), ..Default::default() },
                        )?;
                        date_styles.insert(f, x);
                        x
                    }
                };
                wb.set_style(sheet, &a1, xf)?;
            }
        }
    }
    let last =
        CellRef { row: at.row + rows.len().saturating_sub(1) as u32, col: at.col + width.saturating_sub(1) as u32 };
    let mut v = json!({
        "range": format!("{}!{}", quote_sheet(sheet), Range { first: at, last }.to_a1()),
        "rows": rows.len(),
        "columns": width,
        "numbers": numbers,
        "text": texts,
        "dates": dates,
        "booleans": bools,
    });
    if kept_text > 0 {
        v["formula_like_text"] = json!(kept_text);
    }
    if !column_notes.is_empty() {
        v["column_notes"] = json!(column_notes);
    }
    if truncated > 0 {
        v["truncated"] = json!(truncated);
    }
    Ok(v)
}

/// Import CSV bytes. With `into` (an existing workbook), the data goes to a new
/// sheet; otherwise a new workbook is created. Returns (before, after, report);
/// `before` is the workbook the check compares with (`into`, or a blank one).
pub fn import(csv: &[u8], into: Option<&[u8]>, sheet: Option<&str>, o: &ImportOptions) -> R<(Vec<u8>, Vec<u8>, Value)> {
    let (text, enc) = decode(csv, o.encoding.as_deref())?;
    let delim = o.delimiter.unwrap_or_else(|| detect_delimiter(&text));
    let rows = parse(&text, delim);
    let mut o = o.clone();
    let mut notes = vec![];
    if o.decimal_comma.is_none() && !o.no_types {
        let (comma, n) = detect_decimal_comma(&rows);
        o.decimal_comma = Some(comma);
        if comma {
            notes.push(format!(
                "decimal comma detected: {n} field(s) such as 1 234,50 read as numbers (1234.5); pass decimal_comma=false (CLI --decimal-point) to keep them as text"
            ));
        }
    }
    let o = &o;
    if rows.len() > MAX_ROWS {
        return err(format!("{} rows: an Excel sheet holds at most {MAX_ROWS}", rows.len()));
    }
    if let Some(w) = rows.iter().map(Vec::len).max().filter(|w| *w > MAX_COLS) {
        return err(format!("{w} columns: an Excel sheet holds at most {MAX_COLS}"));
    }
    let name = sheet.unwrap_or("Sheet1").to_string();
    let (before, mut wb) = match into {
        Some(b) => {
            let mut wb = Workbook::open(b.to_vec())?;
            wb.add_sheet(&name, None)?;
            let _ = wb.take_notes();
            (b.to_vec(), wb)
        }
        None => {
            let blank = xle_core::blank_xlsx(&[&name])?;
            (blank.clone(), Workbook::open(blank)?)
        }
    };
    let actual = wb.sheet_names().into_iter().find(|s| s.eq_ignore_ascii_case(&name)).unwrap_or(name.clone());
    let mut stats = write_rows(&mut wb, &actual, &rows, CellRef { row: 1, col: 1 }, o)?;
    let mut out = wb.save()?;
    if o.header && !rows.is_empty() {
        let w = rows[0].len().max(1) as u32;
        let last = xle_core::cellref::col_to_letters(w);
        let q = quote_sheet(&actual);
        let spec = crate::style::StyleSpec {
            change: xle_core::StyleChange {
                bold: Some(true),
                border: Some(Some(("thin".into(), None))),
                border_sides: vec!["bottom".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        out = crate::style::style(&out, &[format!("{q}!A1:{last}1")], None, &spec, true)?.0;
        out = crate::layout::freeze(&out, &format!("{q}!A2"), None)?.0;
        out = crate::layout::columns(&out, &[format!("{q}!A:{last}")], None, None, true, None)?.0;
        notes.push("row 1 formatted as a header (bold, bottom border), frozen, columns autofit".to_string());
    }
    let dname = match delim {
        '\t' => "tab".to_string(),
        c => c.to_string(),
    };
    stats["encoding"] = json!(enc);
    stats["delimiter"] = json!(dname);
    if stats.get("formula_like_text").is_some() {
        notes.push(format!(
            "{} field(s) start with = + - or @ and were kept as text (CSV never creates formulas)",
            stats["formula_like_text"]
        ));
    }
    for n in stats["column_notes"].as_array().cloned().unwrap_or_default() {
        notes.push(n.as_str().unwrap_or("").to_string());
    }
    if let Some(t) = stats.get("truncated") {
        notes.push(format!("{t} field(s) longer than Excel's 32,767 characters were cut"));
    }
    let mut rep = json!({
        "imported": stats,
        "cells_set": 0,
        "changes": [],
    });
    if into.is_some() {
        rep["sheet_added"] = json!(actual);
    } else {
        rep["created"] = json!([actual]);
    }
    if o.header {
        rep["settings_changed"] = json!(["cols", "sheetViews"]);
    }
    crate::add_notes(&mut rep, notes);
    Ok((before, out, rep))
}

/// One cell as CSV text.
fn field_text(c: &xle_core::Cell, meta: &crate::meta::Meta) -> String {
    match &c.value {
        CellValue::Empty => String::new(),
        CellValue::String(s) => s.clone(),
        CellValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        CellValue::Error(e) => e.clone(),
        CellValue::Number(n) => {
            if meta.is_date_style(c.style) {
                if let Some(s) = crate::util::serial_to_iso(*n, meta.date1904) {
                    return s.replace('T', " ");
                }
            }
            match crate::util::num(*n) {
                Value::Number(x) => x.to_string(),
                other => other.to_string(),
            }
        }
    }
}

fn quote(s: &str, delim: char) -> String {
    if s.contains([delim, '"', '\n', '\r']) || s.starts_with(' ') || s.ends_with(' ') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Export a sheet (its used range) or a range as CSV. Returns (csv bytes, report).
pub fn export(bytes: &[u8], target: Option<&str>, sheet: Option<&str>, delim: char, bom: bool) -> R<(Vec<u8>, Value)> {
    let mut d = crate::Doc::open(bytes.to_vec())?;
    let t = target.map(str::to_string).unwrap_or(match sheet {
        Some(s) => quote_sheet(s),
        None => quote_sheet(&crate::read::default_sheet(&d.wb)?),
    });
    let res = crate::read::resolve(&mut d.wb, &d.meta, &t, sheet)?;
    let r = res.range;
    let cells = d.wb.cells_in(&res.sheet, r)?;
    let mut grid: std::collections::BTreeMap<(u32, u32), String> = Default::default();
    let (mut formulas, mut no_value) = (0usize, 0usize);
    let mut last_row = r.first.row;
    for (at, c) in &cells {
        if c.formula.is_some() {
            formulas += 1;
            if c.value == CellValue::Empty {
                no_value += 1;
            }
        }
        let s = field_text(c, &d.meta);
        if !s.is_empty() {
            last_row = last_row.max(at.row);
            grid.insert((at.row, at.col), s);
        }
    }
    let mut out = String::new();
    if bom {
        out.push('\u{FEFF}');
    }
    // Trailing columns with no values (formatted only) are left out.
    let last_col = grid.keys().map(|(_, c)| *c).max().unwrap_or(r.first.col).min(r.last.col);
    let ncols = last_col - r.first.col + 1;
    for row in r.first.row..=last_row {
        let line: Vec<String> = (r.first.col..=last_col)
            .map(|col| grid.get(&(row, col)).map(|s| quote(s, delim)).unwrap_or_default())
            .collect();
        out.push_str(&line.join(&delim.to_string()));
        out.push_str("\r\n");
    }
    let mut rep = json!({
        "exported": format!("{}!{}", quote_sheet(&res.sheet), Range { first: r.first, last: CellRef { row: last_row, col: last_col } }.to_a1()),
        "rows": last_row - r.first.row + 1,
        "columns": ncols,
        "formula_cells": formulas,
    });
    let mut notes = vec![];
    if formulas > 0 {
        notes.push(format!("{formulas} formula cell(s) exported as their saved results"));
    }
    if no_value > 0 {
        notes.push(format!(
            "{no_value} formula cell(s) have no saved result yet (written by a tool, never calculated) and are empty in the CSV: run `xle recalc` first"
        ));
        rep["formulas_without_value"] = json!(no_value);
    }
    if !d.wb.merged(&res.sheet)?.is_empty() {
        notes.push(
            "merged cells: the value is in the first column/row of each merge, the other fields are empty".into(),
        );
    }
    crate::add_notes(&mut rep, notes);
    Ok((out.into_bytes(), rep))
}

/// Text rendering of an import report.
pub fn import_text(r: &Value) -> String {
    let i = &r["imported"];
    let mut s = format!(
        "imported {} rows × {} columns into {} (encoding {}, delimiter {}): {} numbers, {} dates, {} booleans, {} text\n",
        i["rows"], i["columns"], i["range"].as_str().unwrap_or(""), i["encoding"].as_str().unwrap_or(""),
        i["delimiter"].as_str().unwrap_or(""), i["numbers"], i["dates"], i["booleans"], i["text"]
    );
    if let Some(l) = r["not_carried_over"].as_array().filter(|l| !l.is_empty()) {
        s.push_str("not carried over:\n");
        for x in l {
            s.push_str(&format!("  - {}\n", x.as_str().unwrap_or("")));
        }
    }
    s
}

/// Text rendering of an export report.
pub fn export_text(r: &Value) -> String {
    let mut s =
        format!("exported {} ({} rows × {} columns)\n", r["exported"].as_str().unwrap_or(""), r["rows"], r["columns"]);
    for n in r["notes"].as_array().into_iter().flatten() {
        s.push_str(&format!("note: {}\n", n.as_str().unwrap_or("")));
    }
    s
}

/// Parse a delimiter argument: `,` `;` `|` `tab` `\t`.
pub fn delimiter_arg(s: &str) -> R<Option<char>> {
    Ok(match s.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => None,
        "tab" | "\\t" | "\t" => Some('\t'),
        "comma" | "," => Some(','),
        "semicolon" | ";" => Some(';'),
        "pipe" | "|" => Some('|'),
        x if x.chars().count() == 1 => x.chars().next(),
        _ => return err(format!("delimiter {s:?}: use , ; | tab or auto")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quotes_newlines_crlf() {
        let r = parse("a,\"b,c\",\"d \"\"q\"\"\"\r\n1,\"multi\nline\",3\n", ',');
        assert_eq!(r, vec![vec!["a", "b,c", "d \"q\""], vec!["1", "multi\nline", "3"]]);
        assert_eq!(parse("x;y", ';'), vec![vec!["x", "y"]]);
        assert_eq!(parse("a,,\n", ','), vec![vec!["a", "", ""]]);
    }

    #[test]
    fn detects_delimiters() {
        assert_eq!(detect_delimiter("a;b;c\n1;2,5;3\n"), ';');
        assert_eq!(detect_delimiter("a\tb\n1\t2\n"), '\t');
        assert_eq!(detect_delimiter("name,city\n\"Doe; J\",Paris\n"), ',');
    }

    #[test]
    fn types_conservatively() {
        assert_eq!(type_field("42", false), Typed::Number(42.0));
        assert_eq!(type_field("-1.5e3", false), Typed::Number(-1500.0));
        assert_eq!(type_field("1,234,567.5", false), Typed::Number(1234567.5));
        assert_eq!(type_field("2,5", true), Typed::Number(2.5));
        assert_eq!(type_field("1.234,5", true), Typed::Number(1234.5));
        assert_eq!(type_field("007", false), Typed::Text("007".into()));
        assert_eq!(type_field("4111111111111111", false), Typed::Text("4111111111111111".into()));
        assert_eq!(type_field("12%", false), Typed::Percent(0.12, "0%"));
        assert_eq!(type_field("true", false), Typed::Bool(true));
        assert!(matches!(type_field("2024-02-29", false), Typed::Date(_, "yyyy-mm-dd")));
        assert_eq!(type_field("2023-02-29", false), Typed::Text("2023-02-29".into()));
        assert_eq!(type_field("03/04/2024", false), Typed::Text("03/04/2024".into()));
        assert_eq!(type_field("=1+1", false), Typed::Text("=1+1".into()));
        assert_eq!(type_field("-cmd", false), Typed::Text("-cmd".into()));
        assert_eq!(type_field("1,23", false), Typed::Text("1,23".into()));
        assert_eq!(type_field("inf", false), Typed::Text("inf".into()));
    }

    #[test]
    fn decodes() {
        assert_eq!(decode(b"\xEF\xBB\xBFa", None).unwrap().0, "a");
        assert_eq!(decode(b"caf\xE9", None).unwrap(), ("café".into(), "windows-1252 (not UTF-8)".into()));
        assert_eq!(decode(b"\xFF\xFEa\0b\0", None).unwrap().0, "ab");
        assert_eq!(decode(b"\x80", Some("latin1")).unwrap().0, "€");
    }
}
