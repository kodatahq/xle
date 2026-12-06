//! Shared helpers: error type, cell value <-> JSON, dates, A1 areas.

use crate::meta::Meta;
use serde_json::{json, Value};
use xle_core::cellref::{MAX_COL, MAX_ROW};
use xle_core::{Cell, CellRef, CellValue, Range};

/// Error carried to the CLI / bindings as a plain message.
#[derive(Debug)]
pub struct E(pub String);

impl std::fmt::Display for E {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for E {}

macro_rules! from_err {
    ($($t:ty),*) => {$(impl From<$t> for E { fn from(e: $t) -> Self { E(e.to_string()) } })*};
}
from_err!(xle_core::Error, serde_json::Error, std::io::Error, zip::result::ZipError, String, &str);

pub type R<T> = Result<T, E>;

pub fn err<T>(msg: impl Into<String>) -> R<T> {
    Err(E(msg.into()))
}

/// Count start/empty tags with this local name (cheap byte scan).
pub fn count_tag(xml: &[u8], local: &[u8]) -> usize {
    let mut n = 0;
    let mut pat = vec![b'<'];
    pat.extend_from_slice(local);
    for i in memchr::memmem::find_iter(xml, &pat) {
        if matches!(xml.get(i + pat.len()), Some(b' ' | b'>' | b'/' | b'\t' | b'\n' | b'\r')) {
            n += 1;
        }
    }
    // Prefixed form `<x:local`.
    let mut pat2 = vec![b':'];
    pat2.extend_from_slice(local);
    for i in memchr::memmem::find_iter(xml, &pat2) {
        let ok_after = matches!(xml.get(i + pat2.len()), Some(b' ' | b'>' | b'/' | b'\t' | b'\n' | b'\r'));
        let start = xml[..i].iter().rposition(|&c| !(c.is_ascii_alphanumeric() || c == b'_'));
        if ok_after && start.is_some_and(|s| xml[s] == b'<') {
            n += 1;
        }
    }
    n
}

pub fn num(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

/// Days since 1970-01-01 -> (y, m, d). Howard Hinnant's civil_from_days.
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Excel serial -> ISO 8601 (`2024-01-31`, `2024-01-31T13:45:00`, or `13:45:00`).
pub fn serial_to_iso(serial: f64, date1904: bool) -> Option<String> {
    if !(0.0..2_958_466.0).contains(&serial) {
        return None;
    }
    let mut days = serial.floor() as i64;
    let mut secs = ((serial - serial.floor()) * 86_400.0).round() as i64;
    if secs >= 86_400 {
        days += 1;
        secs -= 86_400;
    }
    let time = format!("{:02}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60);
    if days == 0 && !date1904 {
        return Some(time);
    }
    // 1900 system: serial 1 = 1900-01-01, with the fictitious 1900-02-29 (serial 60).
    let unix_days = if date1904 {
        days + days_from_civil(1904, 1, 1)
    } else if days < 60 {
        days - 1 + days_from_civil(1900, 1, 1)
    } else {
        days - 2 + days_from_civil(1900, 1, 1)
    };
    let (y, m, d) = civil(unix_days);
    let date = format!("{y:04}-{m:02}-{d:02}");
    Some(if secs == 0 { date } else { format!("{date}T{time}") })
}

/// ISO date or datetime -> Excel serial.
pub fn iso_to_serial(s: &str, date1904: bool) -> Option<f64> {
    let s = s.trim();
    let (date, time) = match s.split_once(['T', ' ']) {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let mut it = date.split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let ud = days_from_civil(y, m, d);
    let serial_days = if date1904 {
        ud - days_from_civil(1904, 1, 1)
    } else {
        let n = ud - days_from_civil(1900, 1, 1) + 1;
        if n >= 60 {
            n + 1
        } else {
            n
        }
    };
    let mut frac = 0.0;
    if let Some(t) = time {
        let t = t.trim_end_matches('Z');
        let mut p = t.split(':');
        let h: f64 = p.next()?.parse().ok()?;
        let mi: f64 = p.next().unwrap_or("0").parse().ok()?;
        let se: f64 = p.next().unwrap_or("0").parse().ok()?;
        frac = (h * 3600.0 + mi * 60.0 + se) / 86_400.0;
    }
    Some(serial_days as f64 + frac)
}

/// A cell's value as JSON. Numbers with a date format become ISO strings.
pub fn value_json(v: &CellValue, style: Option<u32>, meta: &Meta) -> Value {
    match v {
        CellValue::Empty => Value::Null,
        CellValue::Number(n) => {
            if meta.is_date_style(style) {
                if let Some(s) = serial_to_iso(*n, meta.date1904) {
                    return Value::String(s);
                }
            }
            num(*n)
        }
        CellValue::String(s) => Value::String(s.clone()),
        CellValue::Bool(b) => Value::Bool(*b),
        CellValue::Error(e) => Value::String(e.clone()),
    }
}

/// Compact description of a cell for diffs and edit reports: value, or
/// `{"f": "=…", "v": cached}` for formulas.
pub fn cell_brief(c: &Cell, meta: &Meta) -> Value {
    let v = value_json(&c.value, c.style, meta);
    match &c.formula {
        Some(f) => json!({"f": format!("={f}"), "v": v}),
        None => v,
    }
}

pub fn brief_text(v: &Value) -> String {
    match v {
        Value::Null => "(empty)".into(),
        Value::String(s) => format!("{:?}", truncate(s, 60)),
        Value::Object(o) => match (o.get("f"), o.get("v")) {
            (Some(Value::String(f)), Some(Value::Null) | None) => f.clone(),
            (Some(Value::String(f)), Some(v)) => format!("{f} (cached {})", brief_text(v)),
            _ => v.to_string(),
        },
        v => v.to_string(),
    }
}

/// A number as Excel displays it in General format at most: rounded to 15 significant digits,
/// so float noise (3794.8349999999996) reads as 3794.835. For display only.
pub fn num15(n: f64) -> String {
    if !n.is_finite() || n == 0.0 {
        return n.to_string();
    }
    let r: f64 = format!("{n:.14e}").parse().unwrap_or(n);
    if r.fract() == 0.0 && r.abs() < 9.0e15 {
        format!("{}", r as i64)
    } else {
        r.to_string()
    }
}

/// [`brief_text`] with numbers rounded to 15 significant digits ([`num15`]).
pub fn brief_text15(v: &Value) -> String {
    match v {
        Value::Number(n) if !n.is_i64() && !n.is_u64() => n.as_f64().map(num15).unwrap_or_else(|| v.to_string()),
        Value::Object(o) => match (o.get("f"), o.get("v")) {
            (Some(Value::String(f)), Some(v)) if !v.is_null() => format!("{f} (cached {})", brief_text15(v)),
            _ => brief_text(v),
        },
        _ => brief_text(v),
    }
}

pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

/// Split `Sheet!A1:B2` / `'My sheet'!A1` into (sheet, area). Returns None
/// if there is no sheet qualifier.
pub fn split_sheet(s: &str) -> Option<(String, String)> {
    let s = s.trim().trim_start_matches('=');
    if let Some(rest) = s.strip_prefix('\'') {
        // Quoted sheet name; '' escapes a quote.
        let mut name = String::new();
        let mut chars = rest.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if c == '\'' {
                if matches!(chars.peek(), Some((_, '\''))) {
                    name.push('\'');
                    chars.next();
                    continue;
                }
                let after = &rest[i + 1..];
                return after.strip_prefix('!').map(|a| (name, a.to_string()));
            }
            name.push(c);
        }
        return None;
    }
    let i = s.rfind('!')?;
    Some((s[..i].to_string(), s[i + 1..].to_string()))
}

/// Parse an area: `A1`, `$A$1:$C$9`, whole columns `A:C`, whole rows `3:5`.
pub fn parse_area(a: &str) -> Option<Range> {
    let a = a.trim().replace('$', "");
    if let Some(r) = Range::parse(&a) {
        return Some(r);
    }
    let (x, y) = a.split_once(':').unwrap_or((&a, &a));
    let is_col = |s: &str| !s.is_empty() && s.len() <= 3 && s.chars().all(|c| c.is_ascii_alphabetic());
    let is_row = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if is_col(x) && is_col(y) {
        let c1 = xle_core::cellref::col_of(x.to_ascii_uppercase().as_bytes())?;
        let c2 = xle_core::cellref::col_of(y.to_ascii_uppercase().as_bytes())?;
        return Some(Range {
            first: CellRef { row: 1, col: c1.min(c2) },
            last: CellRef { row: MAX_ROW, col: c1.max(c2) },
        });
    }
    if is_row(x) && is_row(y) {
        let r1: u32 = x.parse().ok()?;
        let r2: u32 = y.parse().ok()?;
        if r1 == 0 || r2 == 0 {
            return None;
        }
        return Some(Range {
            first: CellRef { row: r1.min(r2), col: 1 },
            last: CellRef { row: r1.max(r2), col: MAX_COL },
        });
    }
    None
}

pub fn quote_sheet(name: &str) -> String {
    if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit())
    {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates() {
        assert_eq!(serial_to_iso(45322.0, false).unwrap(), "2024-01-31");
        assert_eq!(serial_to_iso(1.0, false).unwrap(), "1900-01-01");
        assert_eq!(serial_to_iso(61.0, false).unwrap(), "1900-03-01");
        assert_eq!(serial_to_iso(45322.5, false).unwrap(), "2024-01-31T12:00:00");
        assert_eq!(serial_to_iso(0.25, false).unwrap(), "06:00:00");
        assert_eq!(serial_to_iso(0.0, true).unwrap(), "1904-01-01");
        for s in [1.0, 59.0, 61.0, 45322.0] {
            assert_eq!(iso_to_serial(&serial_to_iso(s, false).unwrap(), false), Some(s));
        }
        assert_eq!(iso_to_serial("2024-01-31T12:00", false), Some(45322.5));
    }
    #[test]
    fn areas() {
        assert_eq!(split_sheet("'It''s'!A1").unwrap(), ("It's".into(), "A1".into()));
        assert_eq!(split_sheet("Data!$A$1:$B$2").unwrap(), ("Data".into(), "$A$1:$B$2".into()));
        assert!(split_sheet("A1").is_none());
        assert_eq!(parse_area("$B:$C").unwrap().last.row, MAX_ROW);
        assert_eq!(parse_area("3:4").unwrap().first.row, 3);
        assert_eq!(quote_sheet("My Sheet"), "'My Sheet'");
    }
}
