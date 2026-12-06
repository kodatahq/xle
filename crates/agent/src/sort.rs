//! `xle sort`: sort the rows of a range by one or more key columns, as Excel's Data > Sort does.
//! Whole rows of the range move together (values, formulas with their relative references
//! shifted to the new row, and cell formats). Blank keys sort last, in both directions.

use crate::util::{cell_brief, err, quote_sheet, E, R};
use serde_json::{json, Value};
use std::cmp::Ordering;
use xle_core::{CellRef, CellValue, Range};

/// One sort key: a column of the sheet and its direction.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub col: u32,
    pub desc: bool,
}

/// Excel's ascending order across types: numbers, text (case-insensitive), FALSE, TRUE, errors.
fn rank(v: &CellValue) -> u8 {
    match v {
        CellValue::Number(_) => 0,
        CellValue::String(_) => 1,
        CellValue::Bool(_) => 2,
        CellValue::Error(_) => 3,
        CellValue::Empty => 4,
    }
}

fn blank(v: &CellValue) -> bool {
    matches!(v, CellValue::Empty) || matches!(v, CellValue::String(s) if s.is_empty())
}

fn cmp_values(a: &CellValue, b: &CellValue) -> Ordering {
    match (a, b) {
        (CellValue::Number(x), CellValue::Number(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (CellValue::String(x), CellValue::String(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (CellValue::Bool(x), CellValue::Bool(y)) => x.cmp(y),
        _ => rank(a).cmp(&rank(b)),
    }
}

/// Parse `--by`: `B`, `B:desc`, `B,D:desc`, or header names when the range has a header row
/// (`Amount:desc`). `headers` maps a header text to its column.
pub fn parse_keys(spec: &str, desc_all: bool, headers: &[(String, u32)], range: Range) -> R<Vec<Key>> {
    let mut keys = vec![];
    for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (name, dir) = match part.rsplit_once(':') {
            Some((n, d)) if d.eq_ignore_ascii_case("desc") => (n.trim(), Some(true)),
            Some((n, d)) if d.eq_ignore_ascii_case("asc") => (n.trim(), Some(false)),
            _ => (part, None),
        };
        let by_header = headers.iter().find(|(h, _)| h.trim().eq_ignore_ascii_case(name)).map(|(_, c)| *c);
        let by_letter = (name.len() <= 3 && name.chars().all(|c| c.is_ascii_alphabetic()))
            .then(|| xle_core::cellref::col_of(name.to_ascii_uppercase().as_bytes()))
            .flatten();
        let Some(col) = by_header.or(by_letter) else {
            return err(format!(
                "--by {name:?}: not a column letter{}",
                if headers.is_empty() {
                    "".to_string()
                } else {
                    format!(" or a header ({})", headers.iter().map(|(h, _)| h.as_str()).collect::<Vec<_>>().join(", "))
                }
            ));
        };
        if col < range.first.col || col > range.last.col {
            return err(format!("--by {name:?}: column is outside the range {}", range.to_a1()));
        }
        keys.push(Key { col, desc: dir.unwrap_or(desc_all) });
    }
    if keys.is_empty() {
        return err("--by needs at least one column, e.g. --by B or --by 'C:desc,A'");
    }
    Ok(keys)
}

#[allow(clippy::needless_range_loop)]
/// Sort the rows of `target` (`Sheet!A2:D50`). `header`: the first row is a header and stays put.
pub fn sort(
    bytes: &[u8],
    target: &str,
    sheet: Option<&str>,
    by: &str,
    desc: bool,
    header: bool,
) -> R<(Vec<u8>, Value)> {
    let mut d = crate::Doc::open(bytes.to_vec())?;
    let res = crate::read::resolve(&mut d.wb, &d.meta, target, sheet).map_err(|e| E(format!("{target}: {e}")))?;
    let s = res.sheet.clone();
    let mut r = res.range;
    if res.kind == "table" {
        // A table: sort its data body.
        r.first.row = res.data_first_row.unwrap_or(r.first.row);
        r.last.row = res.data_last_row.unwrap_or(r.last.row);
    } else if let Some(dim) = d.wb.dimension(&s)? {
        // Whole columns (A:D) stop at the used range.
        r.last.row = r.last.row.min(dim.last.row);
    }
    let mut headers = vec![];
    if header || res.kind == "table" {
        let hr = if res.kind == "table" { r.first.row - 1 } else { r.first.row };
        for (at, c) in d.wb.cells_in(
            &s,
            Range { first: CellRef { row: hr, col: r.first.col }, last: CellRef { row: hr, col: r.last.col } },
        )? {
            if let CellValue::String(t) = c.value {
                headers.push((t, at.col));
            }
        }
        if header && res.kind != "table" {
            r.first.row += 1;
        }
    }
    if r.first.row > r.last.row {
        return err(format!("{target}: no rows to sort"));
    }
    for m in d.wb.merged(&s)? {
        let overlap = m.first.row <= r.last.row
            && m.last.row >= r.first.row
            && m.first.col <= r.last.col
            && m.last.col >= r.first.col;
        if overlap {
            return err(format!(
                "{}!{} is merged inside the range: unmerge it first (xle unmerge … --fill), as Excel requires",
                quote_sheet(&s),
                m.to_a1()
            ));
        }
    }
    let keys = parse_keys(by, desc, &headers, r)?;
    let width = (r.last.col - r.first.col + 1) as usize;
    let height = (r.last.row - r.first.row + 1) as usize;
    // Rows as they are now.
    let mut grid: Vec<Vec<xle_core::Cell>> = vec![vec![xle_core::Cell::empty(); width]; height];
    for (at, c) in d.wb.cells_in(&s, r)? {
        grid[(at.row - r.first.row) as usize][(at.col - r.first.col) as usize] = c;
    }
    let mut order: Vec<usize> = (0..height).collect();
    order.sort_by(|&a, &b| {
        for k in &keys {
            let i = (k.col - r.first.col) as usize;
            let (va, vb) = (&grid[a][i].value, &grid[b][i].value);
            let o = match (blank(va), blank(vb)) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater, // blanks last either way
                (false, true) => Ordering::Less,
                _ => {
                    let o = cmp_values(va, vb);
                    if k.desc {
                        o.reverse()
                    } else {
                        o
                    }
                }
            };
            if o != Ordering::Equal {
                return o;
            }
        }
        Ordering::Equal
    });
    let moved = order.iter().enumerate().filter(|(to, from)| *to != **from).count();
    let mut changes = vec![];
    let mut count = 0usize;
    if moved > 0 {
        for (to, &from) in order.iter().enumerate() {
            if to == from {
                continue;
            }
            let drow = to as i64 - from as i64;
            for ci in 0..width {
                let at = CellRef { row: r.first.row + to as u32, col: r.first.col + ci as u32 };
                let a1 = at.to_a1();
                let src = &grid[from][ci];
                let before = &grid[to][ci];
                if src == before {
                    continue;
                }
                match &src.formula {
                    Some(f) => {
                        let f2 = xle_core::formula::shift_formula(f, drow, 0);
                        if crate::calc::array_style(&f2, &|n: &str| crate::calc::name_is_multi(&d.meta, n, 0)).is_some()
                        {
                            d.wb.set_array_formula(&s, &a1, &f2)?;
                        } else {
                            d.wb.set_formula(&s, &a1, &f2)?;
                        }
                    }
                    None if blank(&src.value) => d.wb.clear(&s, &a1)?,
                    None => d.wb.set_value(&s, &a1, src.value.clone())?,
                }
                if src.style != before.style {
                    d.wb.set_style(&s, &a1, src.style.unwrap_or(0))?;
                }
                count += 1;
                if changes.len() < 40 {
                    let after = d.wb.get_cell(&s, &a1)?;
                    changes.push(json!({
                        "cell": format!("{}!{a1}", quote_sheet(&s)),
                        "before": cell_brief(before, &d.meta),
                        "after": cell_brief(&after, &d.meta),
                    }));
                }
            }
        }
    }
    // Excel asks "My data has headers"; we do not guess. Say so when a text first row moved.
    let mut header_note = None;
    if !header && res.kind != "table" && order.first() != Some(&0) {
        let first: Vec<String> = grid[0]
            .iter()
            .filter_map(|c| match &c.value {
                CellValue::String(t) if !t.is_empty() => Some(t.clone()),
                _ => None,
            })
            .collect();
        if !first.is_empty() && first.len() == grid[0].iter().filter(|c| !blank(&c.value)).count() {
            let to = order.iter().position(|x| *x == 0).unwrap_or(0);
            header_note = Some(format!(
                "the first row ({}) was sorted as data and is now row {}; if it is a header, sort again from the original with --header",
                first.join(" | "),
                r.first.row + to as u32
            ));
        }
    }
    let out = d.wb.save()?;
    let keys_txt: Vec<String> = keys
        .iter()
        .map(|k| {
            format!("{}{}", xle_core::cellref::col_to_letters(k.col), if k.desc { " descending" } else { " ascending" })
        })
        .collect();
    let mut rep = json!({
        "sorted": format!("{}!{}", quote_sheet(&s), r.to_a1()),
        "by": keys_txt,
        "rows": height,
        "rows_moved": moved,
        "cells_set": count,
        "changes": changes,
    });
    if count > changes.len() {
        rep["changes_omitted"] = json!(count - changes.len());
    }
    crate::add_notes(
        &mut rep,
        vec![format!(
            "sorted {} row(s) of {}!{} by {} (blanks last; text case-insensitive; numbers before text); {moved} row(s) moved",
            height,
            quote_sheet(&s),
            r.to_a1(),
            keys_txt.join(", ")
        )],
    );
    if let Some(n) = header_note {
        crate::add_notes(&mut rep, vec![n]);
    }
    Ok((out, rep))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn order() {
        assert_eq!(cmp_values(&CellValue::Number(2.0), &CellValue::String("a".into())), Ordering::Less);
        assert_eq!(cmp_values(&CellValue::String("b".into()), &CellValue::String("A".into())), Ordering::Greater);
        let r = Range { first: CellRef { row: 1, col: 1 }, last: CellRef { row: 9, col: 4 } };
        assert_eq!(
            parse_keys("C:desc, a", false, &[], r).unwrap(),
            vec![Key { col: 3, desc: true }, Key { col: 1, desc: false }]
        );
        assert_eq!(parse_keys("Amount", true, &[("Amount".into(), 2)], r).unwrap(), vec![Key { col: 2, desc: true }]);
        assert!(parse_keys("F", false, &[], r).is_err());
    }
}
