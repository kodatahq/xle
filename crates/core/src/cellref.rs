//! A1-style cell references. Rows and columns are 1-based.

use crate::error::{Error, Result};

pub const MAX_ROW: u32 = 1_048_576;
pub const MAX_COL: u32 = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellRef {
    pub row: u32,
    pub col: u32,
}

impl CellRef {
    pub fn new(row: u32, col: u32) -> Result<Self> {
        if row == 0 || row > MAX_ROW || col == 0 || col > MAX_COL {
            return Err(Error::InvalidRef(format!("row {row}, col {col}")));
        }
        Ok(CellRef { row, col })
    }

    /// Parse `B2`, `$B$2` or lowercase `b2`.
    pub fn parse(s: &str) -> Result<Self> {
        parse_a1(s.as_bytes()).ok_or_else(|| Error::InvalidRef(s.to_string()))
    }

    pub fn to_a1(self) -> String {
        format!("{}{}", col_to_letters(self.col), self.row)
    }
}

impl std::fmt::Display for CellRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_a1())
    }
}

pub fn parse_a1(b: &[u8]) -> Option<CellRef> {
    let mut i = 0;
    if i < b.len() && b[i] == b'$' {
        i += 1;
    }
    let mut col: u32 = 0;
    let cs = i;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        col = col * 26 + (b[i].to_ascii_uppercase() - b'A' + 1) as u32;
        i += 1;
        if i - cs > 3 {
            return None;
        }
    }
    if i == cs {
        return None;
    }
    if i < b.len() && b[i] == b'$' {
        i += 1;
    }
    let rs = i;
    let mut row: u32 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        row = row.checked_mul(10)?.checked_add((b[i] - b'0') as u32)?;
        i += 1;
    }
    if i == rs || i != b.len() {
        return None;
    }
    CellRef::new(row, col).ok()
}

/// Parse only the column letters of a reference (`AB12` -> 28).
pub fn col_of(b: &[u8]) -> Option<u32> {
    let mut col: u32 = 0;
    let mut n = 0;
    for &c in b.iter().skip_while(|c| **c == b'$') {
        if c.is_ascii_alphabetic() {
            col = col * 26 + (c.to_ascii_uppercase() - b'A' + 1) as u32;
            n += 1;
        } else {
            break;
        }
    }
    if n == 0 || n > 3 {
        None
    } else {
        Some(col)
    }
}

pub fn col_to_letters(mut col: u32) -> String {
    let mut s = Vec::with_capacity(3);
    while col > 0 {
        let r = (col - 1) % 26;
        s.push(b'A' + r as u8);
        col = (col - 1) / 26;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

/// A rectangular range like `A1:C3` (a single cell is a 1x1 range).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub first: CellRef,
    pub last: CellRef,
}

impl Range {
    pub fn parse(s: &str) -> Option<Range> {
        let mut it = s.split(':');
        let a = parse_a1(it.next()?.as_bytes())?;
        let b = match it.next() {
            Some(x) => parse_a1(x.as_bytes())?,
            None => a,
        };
        if it.next().is_some() {
            return None;
        }
        Some(Range {
            first: CellRef { row: a.row.min(b.row), col: a.col.min(b.col) },
            last: CellRef { row: a.row.max(b.row), col: a.col.max(b.col) },
        })
    }
    pub fn contains(&self, c: CellRef) -> bool {
        c.row >= self.first.row && c.row <= self.last.row && c.col >= self.first.col && c.col <= self.last.col
    }
    pub fn extend(&mut self, c: CellRef) {
        self.first.row = self.first.row.min(c.row);
        self.first.col = self.first.col.min(c.col);
        self.last.row = self.last.row.max(c.row);
        self.last.col = self.last.col.max(c.col);
    }
    pub fn to_a1(self) -> String {
        if self.first == self.last {
            self.first.to_a1()
        } else {
            format!("{}:{}", self.first.to_a1(), self.last.to_a1())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a1() {
        assert_eq!(CellRef::parse("A1").unwrap(), CellRef { row: 1, col: 1 });
        assert_eq!(CellRef::parse("$AB$12").unwrap(), CellRef { row: 12, col: 28 });
        assert_eq!(CellRef::parse("xfd1048576").unwrap().to_a1(), "XFD1048576");
        assert!(CellRef::parse("XFE1").is_err());
        assert!(CellRef::parse("A0").is_err());
        assert!(CellRef::parse("1A").is_err());
        assert_eq!(col_to_letters(703), "AAA");
        let r = Range::parse("C3:A1").unwrap();
        assert_eq!(r.to_a1(), "A1:C3");
        assert!(r.contains(CellRef::parse("B2").unwrap()));
    }
}
