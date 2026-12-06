//! Hide and show rows and sheets, and set row heights. Columns are in `layout.rs`
//! (`set_columns`). Only the `<row>` start tags of the rows asked for change (or empty
//! `<row/>` elements are added for rows that have no cells); for sheets, the `state` in
//! workbook.xml and, when the active sheet is hidden, which tab is active.

use crate::error::{Error, Result};
use crate::layout::root_children;
use crate::structure::splice;
use crate::workbook::Workbook;
use crate::xml::{TokKind, Tokenizer};

/// What to do to a span of rows. `height`: Some(Some(pt)) sets it, Some(None) resets it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RowChange {
    pub hidden: Option<bool>,
    pub height: Option<Option<f64>>,
}

/// Most rows one call may create elements for (hiding rows that hold no cells).
pub const MAX_NEW_ROWS: u32 = 100_000;

/// Set (Some) or remove (None) attribute `key` in the open tag `tag` (`<row …>` or `<row …/>`).
pub(crate) fn set_attr(tag: &str, key: &str, value: Option<&str>) -> String {
    let pat = format!(" {key}=\"");
    let mut s = tag.to_string();
    if let Some(i) = s.find(&pat) {
        let vstart = i + pat.len();
        let vend = vstart + s[vstart..].find('"').unwrap_or(0);
        match value {
            Some(v) => s.replace_range(vstart..vend, v),
            None => s.replace_range(i..vend + 1, ""),
        }
    } else if let Some(v) = value {
        let close = if s.ends_with("/>") { s.len() - 2 } else { s.len() - 1 };
        s.insert_str(close, &format!(" {key}=\"{v}\""));
    }
    s
}

fn fmt_height(h: f64) -> String {
    let s = format!("{:.2}", h);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl Workbook {
    /// Apply `ch` to rows `r1..=r2` of `sheet`. Returns how many rows changed.
    pub fn set_rows(&mut self, sheet: &str, r1: u32, r2: u32, ch: &RowChange) -> Result<usize> {
        if r1 == 0 || r2 < r1 || r2 > 1_048_576 {
            return Err(Error::InvalidRef(format!("rows {r1}:{r2}")));
        }
        if let Some(Some(h)) = ch.height {
            if !(0.0..=409.0).contains(&h) {
                return Err(Error::Refused(format!("row height {h}: Excel allows 0 to 409 points")));
            }
        }
        self.flush()?;
        let si = self.sheet_idx(sheet)?;
        if self.sheets[si].kind != crate::workbook::SheetKind::Worksheet {
            return Err(Error::NotAWorksheet(sheet.to_string()));
        }
        let part = self.sheets[si].part.clone().ok_or_else(|| Error::Package(format!("sheet {sheet} has no part")))?;
        let x = self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))?;
        let (pfx, _, _) = root_children(&x)?;
        // Rows that exist: number -> span of the open tag (or the whole empty element).
        let mut rows: Vec<(u32, usize, usize)> = vec![];
        let mut data: Option<(usize, usize, bool)> = None; // (inner start, inner end / insert pos, self-closing)
        let mut tz = Tokenizer::new(&x);
        while let Some(t) = tz.next_tok()? {
            match (t.kind, t.local(&x)) {
                (TokKind::Start, b"sheetData") => data = Some((t.end, t.end, false)),
                (TokKind::Empty, b"sheetData") => data = Some((t.start, t.end, true)),
                (TokKind::End, b"sheetData") => {
                    if let Some(d) = data.as_mut() {
                        d.1 = t.start;
                    }
                    break;
                }
                (TokKind::Start | TokKind::Empty, b"row") => {
                    let r = t.attr(&x, b"r").and_then(|v| std::str::from_utf8(v).ok()?.parse::<u32>().ok());
                    let Some(r) = r else {
                        return Err(Error::Refused(format!(
                            "{sheet}: rows without numbers (r=…) cannot be changed safely; open and save the file in Excel first"
                        )));
                    };
                    rows.push((r, t.start, t.end));
                    if t.kind == TokKind::Start {
                        tz.skip_to_end()?;
                    }
                }
                _ => {}
            }
        }
        let Some((d0, d1, self_closing)) = data else { return Err(Error::Xml(format!("{part}: no <sheetData>"))) };
        let adds = ch.hidden == Some(true) || matches!(ch.height, Some(Some(_)));
        let existing: std::collections::HashSet<u32> = rows.iter().map(|r| r.0).collect();
        let missing = if adds { (r1..=r2).filter(|r| !existing.contains(r)).count() as u32 } else { 0 };
        if missing > MAX_NEW_ROWS {
            return Err(Error::Refused(format!(
                "rows {r1}:{r2}: {missing} of them hold nothing and would each need a row element; change at most {MAX_NEW_ROWS} empty rows at once"
            )));
        }
        let new_tag = |tag: &str| -> String {
            let mut s = tag.to_string();
            match ch.hidden {
                Some(true) => s = set_attr(&s, "hidden", Some("1")),
                Some(false) => s = set_attr(&s, "hidden", None),
                None => {}
            }
            match ch.height {
                Some(Some(h)) => {
                    s = set_attr(&s, "ht", Some(&fmt_height(h)));
                    s = set_attr(&s, "customHeight", Some("1"));
                }
                Some(None) => {
                    s = set_attr(&s, "ht", None);
                    s = set_attr(&s, "customHeight", None);
                }
                None => {}
            }
            s
        };
        let new_row = |r: u32| new_tag(&format!("<{pfx}row r=\"{r}\"/>"));
        // Rebuild the sheetData span: edits in place, new rows in order.
        let mut out: Vec<u8> = Vec::with_capacity(x.len() + 64);
        let mut changed = 0usize;
        let mut last = if self_closing { d1 } else { d0 };
        if self_closing {
            out.extend_from_slice(&x[..d0]);
            out.extend_from_slice(format!("<{pfx}sheetData>").as_bytes());
        } else {
            out.extend_from_slice(&x[..d0]);
        }
        let mut next_new = r1;
        let emit_new_until = |out: &mut Vec<u8>, limit: u32, changed: &mut usize, next_new: &mut u32| {
            if !adds {
                return;
            }
            while *next_new <= r2 && *next_new < limit {
                if !existing.contains(next_new) {
                    out.extend_from_slice(new_row(*next_new).as_bytes());
                    *changed += 1;
                }
                *next_new += 1;
            }
        };
        for &(r, s, e) in &rows {
            emit_new_until(&mut out, r, &mut changed, &mut next_new);
            out.extend_from_slice(&x[last..s]);
            if (r1..=r2).contains(&r) {
                let tag = String::from_utf8_lossy(&x[s..e]).into_owned();
                let nt = new_tag(&tag);
                if nt != tag {
                    changed += 1;
                }
                // A row with no cells and nothing left but its number is dropped, so hiding then
                // showing empty rows gives back the original.
                let bare = nt.ends_with("/>") && nt == format!("<{pfx}row r=\"{r}\"/>");
                if !bare {
                    out.extend_from_slice(nt.as_bytes());
                }
            } else {
                out.extend_from_slice(&x[s..e]);
            }
            last = e;
        }
        if self_closing {
            emit_new_until(&mut out, u32::MAX, &mut changed, &mut next_new);
            out.extend_from_slice(format!("</{pfx}sheetData>").as_bytes());
            out.extend_from_slice(&x[d1..]);
        } else {
            out.extend_from_slice(&x[last..d1]);
            emit_new_until(&mut out, u32::MAX, &mut changed, &mut next_new);
            out.extend_from_slice(&x[d1..]);
        }
        if changed > 0 {
            self.pkg.write(&part, out);
            self.loaded.remove(&si);
        }
        Ok(changed)
    }

    /// Show or hide a sheet (`visible`, `hidden`, `veryHidden`). Hiding the active sheet makes
    /// the first visible sheet active, as Excel does. Returns the newly active sheet, if any.
    pub fn set_sheet_visibility(&mut self, sheet: &str, state: &str) -> Result<Option<String>> {
        let si = self.sheet_idx(sheet)?;
        self.set_sheet_state(sheet, state)?;
        if state == "visible" {
            return Ok(None);
        }
        let wb_part = self.wb_part.clone();
        let x = self.pkg.read(&wb_part)?.unwrap_or_default();
        let mut tz = Tokenizer::new(&x);
        while let Some(t) = tz.next_tok()? {
            if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&x) == b"workbookView" {
                let active = t
                    .attr(&x, b"activeTab")
                    .and_then(|v| std::str::from_utf8(v).ok()?.parse::<usize>().ok())
                    .unwrap_or(0);
                if active != si {
                    return Ok(None);
                }
                let Some(ni) = self.sheets.iter().position(|s| s.state == "visible") else { return Ok(None) };
                let tag = String::from_utf8_lossy(&x[t.start..t.end]).into_owned();
                let mut nt = set_attr(&tag, "activeTab", Some(&ni.to_string()));
                // firstSheet (the leftmost tab shown) must not be past the active one.
                if let Some(fs) =
                    t.attr(&x, b"firstSheet").and_then(|v| std::str::from_utf8(v).ok()?.parse::<usize>().ok())
                {
                    if fs > ni {
                        nt = set_attr(&nt, "firstSheet", Some(&ni.to_string()));
                    }
                }
                self.pkg.write(&wb_part, splice(&x, t.start, t.end, nt.as_bytes()));
                // The hidden sheet's tab is no longer selected; the new active one is.
                self.set_tab_selected(si, false)?;
                self.set_tab_selected(ni, true)?;
                return Ok(Some(self.sheets[ni].name.clone()));
            }
        }
        Ok(None)
    }

    fn set_tab_selected(&mut self, si: usize, on: bool) -> Result<()> {
        let Some(part) = self.sheets[si].part.clone() else { return Ok(()) };
        let Some(x) = self.pkg.read(&part)? else { return Ok(()) };
        let mut tz = Tokenizer::new(&x);
        while let Some(t) = tz.next_tok()? {
            if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&x) == b"sheetView" {
                let tag = String::from_utf8_lossy(&x[t.start..t.end]).into_owned();
                let nt = set_attr(&tag, "tabSelected", on.then_some("1"));
                if nt != tag {
                    self.pkg.write(&part, splice(&x, t.start, t.end, nt.as_bytes()));
                    self.loaded.remove(&si);
                }
                return Ok(());
            }
            if t.kind == TokKind::Start && t.local(&x) == b"sheetData" {
                return Ok(());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attrs() {
        assert_eq!(set_attr("<row r=\"3\">", "hidden", Some("1")), "<row r=\"3\" hidden=\"1\">");
        assert_eq!(set_attr("<row r=\"3\"/>", "ht", Some("20")), "<row r=\"3\" ht=\"20\"/>");
        assert_eq!(set_attr("<row r=\"3\" hidden=\"1\" spans=\"1:2\">", "hidden", None), "<row r=\"3\" spans=\"1:2\">");
        assert_eq!(set_attr("<row r=\"3\" ht=\"15\">", "ht", Some("30")), "<row r=\"3\" ht=\"30\">");
    }
}
