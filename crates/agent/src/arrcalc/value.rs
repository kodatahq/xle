//! Values of the array evaluator: scalars, arrays (with a compact uniform tail so that whole-column
//! references stay cheap) and references.

use std::rc::Rc;

/// "Value not known": produced where Excel's behaviour depends on something the evaluator does not
/// model (locale date parsing, collation of punctuation, unsorted approximate lookups…). It behaves
/// like an error value, is never swallowed by IFERROR/ISERROR/AGGREGATE, and a formula whose result
/// holds it is reported as not computable.
pub const UNKNOWN: &str = "#UNKNOWN";

#[derive(Debug, Clone, PartialEq)]
pub enum S {
    Empty,
    Num(f64),
    Text(String),
    Bool(bool),
    Err(&'static str),
}

impl S {
    pub fn is_err(&self) -> bool {
        matches!(self, S::Err(_))
    }
    pub fn unknown() -> S {
        S::Err(UNKNOWN)
    }
}

/// A rectangular array. Rows `stored..rows` all equal `tail` (a whole-column reference past the
/// used range, or anything computed from one).
#[derive(Debug, Clone)]
pub struct Arr {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<S>,
    pub stored: usize,
    pub tail: Vec<S>,
}

impl Arr {
    pub fn new(rows: usize, cols: usize, data: Vec<S>) -> Arr {
        debug_assert_eq!(data.len(), rows * cols);
        Arr { rows, cols, data, stored: rows, tail: vec![] }
    }
    pub fn scalar(s: S) -> Arr {
        Arr::new(1, 1, vec![s])
    }
    pub fn get(&self, r: usize, c: usize) -> &S {
        if r < self.stored {
            &self.data[r * self.cols + c]
        } else {
            &self.tail[c]
        }
    }
    pub fn len(&self) -> usize {
        self.rows * self.cols
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Elements in row-major order with their multiplicity (tail rows collapse).
    pub fn runs(&self) -> impl Iterator<Item = (&S, usize)> {
        let reps = self.rows - self.stored;
        self.data.iter().map(|s| (s, 1)).chain(self.tail.iter().filter(move |_| reps > 0).map(move |s| (s, reps)))
    }
    /// Every element in row-major order (expands the tail).
    pub fn iter(&self) -> impl Iterator<Item = &S> {
        (0..self.rows).flat_map(move |r| (0..self.cols).map(move |c| self.get(r, c)))
    }
    pub fn map(&self, f: &mut dyn FnMut(&S) -> S) -> Arr {
        Arr {
            rows: self.rows,
            cols: self.cols,
            data: self.data.iter().map(&mut *f).collect(),
            stored: self.stored,
            tail: self.tail.iter().map(f).collect(),
        }
    }
    /// Materialize the tail (for functions that reorder elements). Refused above `limit` cells.
    pub fn dense(&self, limit: usize) -> Option<Arr> {
        if self.stored == self.rows {
            return Some(self.clone());
        }
        if self.len() > limit {
            return None;
        }
        Some(Arr::new(self.rows, self.cols, self.iter().cloned().collect()))
    }
    pub fn row(&self, r: usize) -> Vec<S> {
        (0..self.cols).map(|c| self.get(r, c).clone()).collect()
    }
}

/// A reference to a rectangular area (1-based, inclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Area {
    pub sheet: usize,
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
}

impl Area {
    pub fn rows(&self) -> usize {
        (self.r2 - self.r1 + 1) as usize
    }
    pub fn cols(&self) -> usize {
        (self.c2 - self.c1 + 1) as usize
    }
    pub fn single(&self) -> bool {
        self.r1 == self.r2 && self.c1 == self.c2
    }
}

#[derive(Debug, Clone)]
pub enum V {
    S(S),
    A(Rc<Arr>),
    R(Area),
}

impl V {
    pub fn err(e: &'static str) -> V {
        V::S(S::Err(e))
    }
    pub fn num(n: f64) -> V {
        V::S(num(n))
    }
}

/// A number result: non-finite becomes #NUM!.
pub fn num(n: f64) -> S {
    if n.is_finite() {
        S::Num(if n == 0.0 { 0.0 } else { n })
    } else {
        S::Err("#NUM!")
    }
}

/// Number to text the way Excel converts it in `&` and text functions (General format, 15
/// significant digits). Exponent notation is not modelled: those values are unknown.
pub fn num_text(n: f64) -> Option<String> {
    if n == 0.0 {
        return Some("0".into());
    }
    if n.fract() == 0.0 && n.abs() < 1e15 {
        return Some(format!("{}", n as i64));
    }
    let s = format!("{:.14e}", n);
    let (mant, exp) = s.split_once('e')?;
    let exp: i32 = exp.parse().ok()?;
    if !(-10..15).contains(&exp) {
        return None;
    }
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let mut out = String::new();
    if exp >= 0 {
        let int_len = (exp + 1) as usize;
        let (i, f) = digits.split_at(int_len.min(digits.len()));
        out.push_str(i);
        let f = f.trim_end_matches('0');
        if !f.is_empty() {
            out.push('.');
            out.push_str(f);
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(digits.trim_end_matches('0'));
    }
    if neg {
        out.insert(0, '-');
    }
    Some(out)
}

/// Text to number as Excel coerces it in arithmetic. `Err(None)` = #VALUE!, `Err(Some(()))` = unknown
/// (the text could be a date, time, currency or other locale-dependent form).
pub fn text_num(t: &str) -> Result<f64, bool> {
    let s = t.trim_matches(' ');
    if s.is_empty() {
        return Err(false);
    }
    let (body, pct) = match s.strip_suffix('%') {
        Some(b) => (b.trim_end_matches(' '), true),
        None => (s, false),
    };
    let plain = body.trim_start_matches(['+', '-']);
    let ok_chars = plain.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b',' || b == b'e' || b == b'E')
        && plain.bytes().any(|b| b.is_ascii_digit())
        && body.len() - plain.len() <= 1;
    if ok_chars {
        // Thousands separators: groups of three digits only.
        let mut ok = true;
        if plain.contains(',') {
            let int = plain.split(['.', 'e', 'E']).next().unwrap_or("");
            let groups: Vec<&str> = int.split(',').collect();
            ok = !groups[0].is_empty() && groups[0].len() <= 3 && groups[1..].iter().all(|g| g.len() == 3);
        }
        if !ok {
            return Err(true);
        }
        if let Ok(n) = body.replace(',', "").parse::<f64>() {
            return Ok(if pct { n / 100.0 } else { n });
        }
    }
    // Could Excel read it as a date, time, fraction or currency?
    let has_digit = s.bytes().any(|b| b.is_ascii_digit());
    let lower = s.to_ascii_lowercase();
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    // Letters other than month names and AM/PM rule a date out ("212-125-OR1").
    let mut rest = lower.clone();
    for w in [
        "january",
        "february",
        "march",
        "april",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
        "sept",
    ] {
        rest = rest.replace(w, "");
    }
    for w in MONTHS.iter().chain(["am", "pm"].iter()) {
        rest = rest.replace(w, "");
    }
    let other_letters = rest.bytes().any(|b| b.is_ascii_alphabetic());
    let datey = has_digit
        && !other_letters
        && (s.contains(['/', ':', '-', '$', '€', '£', '('])
            || MONTHS.iter().any(|m| lower.contains(m))
            || s.contains(' '));
    Err(datey || !s.is_ascii())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn number_text() {
        assert_eq!(num_text(0.1 + 0.2).unwrap(), "0.3");
        assert_eq!(num_text(1.0 / 3.0).unwrap(), "0.333333333333333");
        assert_eq!(num_text(-12.5).unwrap(), "-12.5");
        assert_eq!(num_text(123456789012.0).unwrap(), "123456789012");
        assert_eq!(num_text(0.001).unwrap(), "0.001");
        assert!(num_text(1e20).is_none());
        assert_eq!(text_num(" 12 "), Ok(12.0));
        assert_eq!(text_num("1,234.5"), Ok(1234.5));
        assert_eq!(text_num("50%"), Ok(0.5));
        assert_eq!(text_num("-3e2"), Ok(-300.0));
        assert_eq!(text_num("abc"), Err(false));
        assert_eq!(text_num(""), Err(false));
        assert_eq!(text_num("1/2/2020"), Err(true));
        assert_eq!(text_num("Jan 5"), Err(true));
        assert_eq!(text_num("12,34"), Err(true));
        assert_eq!(text_num("212-125-OR1"), Err(false));
        assert_eq!(text_num("TIE-V1625B"), Err(false));
        assert_eq!(text_num("3 March 2021"), Err(true));
        assert_eq!(text_num("10:30 pm"), Err(true));
    }
}
