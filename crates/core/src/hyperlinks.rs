//! Cell hyperlinks (Insert > Link): to a web or mail address (an external relationship) or to a
//! place in the workbook (`location`). Only the sheet's `<hyperlinks>` and, for an address, its
//! rels change; the cell's text and look are set by the caller.

use crate::cellref::CellRef;
use crate::charts::ensure_r_namespace;
use crate::error::{Error, Result};
use crate::layout::{root_children, set_child};
use crate::rels::{parse_rels, rels_path_for};
use crate::sheets::add_relationship;
use crate::structure::splice;
use crate::workbook::{SheetKind, Workbook};
use crate::xml::{escape, unescape, TokKind, Tokenizer};

const REL_LINK: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

/// Where a link goes.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkTarget {
    /// `https://…`, `mailto:…`, a file path: stored as an external relationship.
    Address(String),
    /// A place in the workbook: `'Sheet 2'!A1` or a defined name.
    Location(String),
}

/// An existing hyperlink element on a sheet.
#[derive(Debug, Clone)]
struct LinkEl {
    span: (usize, usize),
    rid: Option<String>,
}

impl Workbook {
    fn hyperlink_els(&mut self, part: &str, at: CellRef) -> Result<Vec<LinkEl>> {
        let x = self.pkg.read(part)?.unwrap_or_default();
        let mut out = vec![];
        let mut tz = Tokenizer::new(&x);
        while let Some(t) = tz.next_tok()? {
            if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&x) == b"hyperlink" {
                let r = t.attr(&x, b"ref").map(|v| unescape(v).replace('$', "")).unwrap_or_default();
                let hit = match r.split_once(':') {
                    None => CellRef::parse(&r).ok() == Some(at),
                    Some(_) => crate::cellref::Range::parse(&r).is_some_and(|g| g.contains(at)),
                };
                if hit {
                    if r.contains(':') {
                        return Err(Error::Refused(format!(
                            "{} is part of a hyperlink over {r}; change it in Excel",
                            at.to_a1()
                        )));
                    }
                    let end = if t.kind == TokKind::Start {
                        tz.skip_to_end()?;
                        tz.position()
                    } else {
                        t.end
                    };
                    let rid = t.attrs(&x).find(|(k, _)| k.ends_with(b":id")).map(|(_, v)| unescape(v).into_owned());
                    out.push(LinkEl { span: (t.start, end), rid });
                }
            }
        }
        Ok(out)
    }

    /// Link `at` to `target` (replacing a link already on the cell). Returns true if one was replaced.
    pub fn set_hyperlink(
        &mut self,
        sheet: &str,
        at: CellRef,
        target: &LinkTarget,
        tooltip: Option<&str>,
    ) -> Result<bool> {
        let replaced = self.remove_hyperlink(sheet, at)?;
        let si = self.sheet_idx(sheet)?;
        let part = self.sheets[si].part.clone().ok_or_else(|| Error::Package(format!("sheet {sheet} has no part")))?;
        let tip = tooltip.map(|t| format!(" tooltip=\"{}\"", escape(t))).unwrap_or_default();
        let sx = self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))?;
        let (sx, el) = match target {
            LinkTarget::Address(url) => {
                let rels_path = rels_path_for(&part);
                let (nr, rid) = add_relationship(self.pkg.read(&rels_path)?, REL_LINK, url, true)?;
                self.pkg.write(&rels_path, nr);
                let (sx, rp) = ensure_r_namespace(&sx)?;
                (sx, format!(" {rp}:id=\"{rid}\"{tip}"))
            }
            LinkTarget::Location(loc) => (sx, format!(" location=\"{}\"{tip}", escape(loc))),
        };
        let (pfx, kids, _) = root_children(&sx)?;
        let link = format!("<{pfx}hyperlink ref=\"{}\"{el}/>", at.to_a1());
        let nx = match kids.iter().find(|k| k.local == b"hyperlinks") {
            Some(k) => {
                let whole = &sx[k.start..k.end];
                if memchr::memchr(b'>', whole) == Some(whole.len() - 1) && whole.ends_with(b"/>") {
                    // <hyperlinks/>
                    splice(&sx, k.start, k.end, format!("<{pfx}hyperlinks>{link}</{pfx}hyperlinks>").as_bytes())
                } else {
                    let close = k.end - format!("</{pfx}hyperlinks>").len();
                    splice(&sx, close, close, link.as_bytes())
                }
            }
            None => {
                let el = format!("<{pfx}hyperlinks>{link}</{pfx}hyperlinks>");
                set_child(&sx, b"hyperlinks", Some(el.as_bytes()))?.unwrap_or(sx)
            }
        };
        self.pkg.write(&part, nx);
        self.loaded.remove(&si);
        Ok(replaced)
    }

    /// Remove the hyperlink on `at` (and its relationship when nothing else uses it). An emptied
    /// `<hyperlinks>` goes too. Returns true if there was one.
    pub fn remove_hyperlink(&mut self, sheet: &str, at: CellRef) -> Result<bool> {
        self.flush()?;
        let si = self.sheet_idx(sheet)?;
        if self.sheets[si].kind != SheetKind::Worksheet {
            return Err(Error::NotAWorksheet(sheet.to_string()));
        }
        let part = self.sheets[si].part.clone().ok_or_else(|| Error::Package(format!("sheet {sheet} has no part")))?;
        let els = self.hyperlink_els(&part, at)?;
        if els.is_empty() {
            return Ok(false);
        }
        let sx = self.pkg.read(&part)?.unwrap_or_default();
        let spans: Vec<(usize, usize)> = els.iter().map(|e| e.span).collect();
        let mut nx = crate::rels::remove_spans(&sx, &spans);
        nx = crate::delete::drop_empty(&nx, b"hyperlinks");
        // Relationships no other hyperlink uses.
        let rels_path = rels_path_for(&part);
        if let Some(rx) = self.pkg.read(&rels_path)? {
            let rels = parse_rels(&rx)?;
            let mut cut = vec![];
            for e in &els {
                let Some(rid) = &e.rid else { continue };
                let still = memchr::memmem::find(&nx, format!("\"{rid}\"").as_bytes()).is_some();
                if !still {
                    if let Some(r) = rels.iter().find(|r| &r.id == rid) {
                        cut.push(r.span);
                    }
                }
            }
            if !cut.is_empty() {
                let nr = crate::rels::remove_spans(&rx, &cut);
                if parse_rels(&nr)?.is_empty() {
                    self.pkg.remove(&rels_path);
                } else {
                    self.pkg.write(&rels_path, nr);
                }
            }
        }
        self.pkg.write(&part, nx);
        self.loaded.remove(&si);
        Ok(true)
    }
}
