//! Cell notes (Excel's legacy comments: Review > New Note). A note is a `<comment>` in the
//! sheet's comments part plus a hidden VML shape that Excel draws when you hover the cell.
//! Adding one to a sheet without notes creates both parts, their relationships, content types
//! and the sheet's `<legacyDrawing>`; otherwise only those two parts change. Threaded comments
//! (Excel 365 conversations) are left alone: a cell that has one is refused.

use crate::cellref::CellRef;
use crate::charts::ensure_r_namespace;
use crate::error::{Error, Result};
use crate::layout::{root_children, set_child};
use crate::rels::{find_override, parse_rels, rels_path_for, resolve_target, Relationship};
use crate::sheets::{add_relationship, ensure_content_type, relative_path};
use crate::structure::splice;
use crate::workbook::{SheetKind, Workbook};
use crate::xml::{collect_text, escape, escape_text, unescape, TokKind, Tokenizer};

const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL_COMMENTS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";
const REL_VML: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing";
const CT_COMMENTS: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml";
const CT_VML: &str = "application/vnd.openxmlformats-officedocument.vmlDrawing";

/// The note shape type Excel declares once per VML part.
const SHAPETYPE: &str = "<v:shapetype id=\"_x0000_t202\" coordsize=\"21600,21600\" o:spt=\"202\" path=\"m,l,21600r21600,l21600,xe\"><v:stroke joinstyle=\"miter\"/><v:path gradientshapeok=\"t\" o:connecttype=\"rect\"/></v:shapetype>";

/// Where a sheet keeps its notes.
struct Parts {
    sheet_part: String,
    rels: Vec<Relationship>,
    comments: Option<String>,
    vml: Option<String>,
}

impl Workbook {
    fn note_parts(&mut self, sheet: &str) -> Result<(usize, Parts)> {
        self.flush()?;
        let si = self.sheet_idx(sheet)?;
        if self.sheets[si].kind != SheetKind::Worksheet {
            return Err(Error::NotAWorksheet(sheet.to_string()));
        }
        let part = self.sheets[si].part.clone().ok_or_else(|| Error::Package(format!("sheet {sheet} has no part")))?;
        let rels = match self.pkg.read(&rels_path_for(&part))? {
            Some(x) => parse_rels(&x)?,
            None => vec![],
        };
        let find = |suffix: &str| {
            rels.iter().find(|r| !r.external && r.rel_type.ends_with(suffix)).map(|r| resolve_target(&part, &r.target))
        };
        let comments = find("/comments");
        // The VML the sheet's <legacyDrawing> points at (not the header/footer one).
        let sx = self.pkg.read(&part)?.unwrap_or_default();
        let mut vml = None;
        let mut tz = Tokenizer::new(&sx);
        while let Some(t) = tz.next_tok()? {
            if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&sx) == b"legacyDrawing" {
                let id = t
                    .attrs(&sx)
                    .find(|(k, _)| k.ends_with(b":id") || *k == b"id")
                    .map(|(_, v)| unescape(v).into_owned());
                vml = id.and_then(|id| rels.iter().find(|r| r.id == id)).map(|r| resolve_target(&part, &r.target));
                break;
            }
        }
        // A threaded comment on the cell is checked by the caller.
        Ok((si, Parts { sheet_part: part, rels, comments, vml }))
    }

    /// Cells of `sheet` that hold a threaded comment (Excel 365 conversations).
    fn threaded_cells(&mut self, p: &Parts) -> Result<Vec<CellRef>> {
        let mut out = vec![];
        for r in p.rels.iter().filter(|r| !r.external && r.rel_type.ends_with("/threadedComment")) {
            let Some(x) = self.pkg.read(&resolve_target(&p.sheet_part, &r.target))? else { continue };
            let mut tz = Tokenizer::new(&x);
            while let Some(t) = tz.next_tok()? {
                if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&x) == b"threadedComment" {
                    if let Some(c) = t.attr(&x, b"ref").and_then(|v| CellRef::parse(&unescape(v)).ok()) {
                        out.push(c);
                    }
                }
            }
        }
        Ok(out)
    }

    /// Notes on `sheet`: (cell, author, text).
    pub fn notes(&mut self, sheet: &str) -> Result<Vec<(CellRef, String, String)>> {
        let (_, p) = self.note_parts(sheet)?;
        let Some(cp) = p.comments else { return Ok(vec![]) };
        let x = self.pkg.read(&cp)?.unwrap_or_default();
        let (authors, list) = parse_comments(&x)?;
        Ok(list.into_iter().map(|c| (c.at, authors.get(c.author).cloned().unwrap_or_default(), c.text)).collect())
    }

    /// Add a note to `cell`, or replace the text of the one already there. Returns the old text.
    pub fn set_note(&mut self, sheet: &str, cell: CellRef, text: &str, author: &str) -> Result<Option<String>> {
        let (si, p) = self.note_parts(sheet)?;
        if self.threaded_cells(&p)?.contains(&cell) {
            return Err(Error::Refused(format!(
                "{}!{} has a threaded comment (a conversation); reply to it in Excel instead of adding a note",
                sheet,
                cell.to_a1()
            )));
        }
        let author = if author.trim().is_empty() { "xle" } else { author.trim() };
        let mut ct = self.pkg.read("[Content_Types].xml")?.unwrap_or_default();
        let mut sheet_rels = self.pkg.read(&rels_path_for(&p.sheet_part))?;
        let mut sheet_xml = None;

        // 1. The comment.
        let old = match &p.comments {
            Some(cp) => {
                let x = self.pkg.read(cp)?.ok_or_else(|| {
                    Error::Refused(format!("{sheet} refers to a comments part ({cp}) that is missing from the file"))
                })?;
                let (nx, old) = upsert_comment(&x, cell, text, author)?;
                self.pkg.write(cp, nx);
                old
            }
            None => {
                let cp = self.free_part("xl", "comments", "xml");
                let xml = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<comments xmlns=\"{NS_MAIN}\"><authors><author>{}</author></authors><commentList>{}</commentList></comments>",
                    escape_text(author),
                    comment_xml("", cell, 0, text)
                );
                self.pkg.write(&cp, xml.into_bytes());
                if let Some(n) = ensure_content_type(&ct, &cp, CT_COMMENTS)? {
                    ct = n;
                }
                let (nr, _) = add_relationship(sheet_rels, REL_COMMENTS, &relative_path(&p.sheet_part, &cp), false)?;
                sheet_rels = Some(nr);
                None
            }
        };

        // 2. The shape Excel shows on hover.
        match &p.vml {
            Some(vp) => {
                let v = self.pkg.read(vp)?.ok_or_else(|| {
                    Error::Refused(format!("{sheet} refers to a VML drawing ({vp}) that is missing from the file"))
                })?;
                if find_shape(&v, cell)?.is_none() {
                    let block = vml_blocks(&v).first().copied();
                    let id = next_shape_id(&v, block.unwrap_or(1));
                    let mut add = String::new();
                    if memchr::memmem::find(&v, b"_x0000_t202").is_none() {
                        add.push_str(SHAPETYPE);
                    }
                    add.push_str(&shape_xml(cell, id));
                    let close = memchr::memmem::rfind(&v, b"</xml>")
                        .ok_or_else(|| Error::Xml(format!("{vp}: VML without </xml>")))?;
                    self.pkg.write(vp, splice(&v, close, close, add.as_bytes()));
                }
            }
            None => {
                let vp = self.free_part("xl/drawings", "vmlDrawing", "vml");
                // A shape-id block no other VML part uses (ids block*1024+1 …).
                let mut used = vec![];
                for n in self.pkg.part_names().into_iter().filter(|n| n.to_ascii_lowercase().ends_with(".vml")) {
                    if let Some(x) = self.pkg.read(&n)? {
                        used.extend(vml_blocks(&x));
                    }
                }
                let block = used.iter().max().map(|m| m + 1).unwrap_or(1);
                let xml = format!(
                    "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><o:shapelayout v:ext=\"edit\"><o:idmap v:ext=\"edit\" data=\"{block}\"/></o:shapelayout>{SHAPETYPE}{}</xml>",
                    shape_xml(cell, block * 1024 + 1)
                );
                self.pkg.write(&vp, xml.into_bytes());
                if let Some(n) = ensure_content_type(&ct, &vp, CT_VML)? {
                    ct = n;
                }
                let (nr, rid) = add_relationship(sheet_rels, REL_VML, &relative_path(&p.sheet_part, &vp), false)?;
                sheet_rels = Some(nr);
                let sx = self.pkg.read(&p.sheet_part)?.unwrap_or_default();
                let (pfx, _, _) = root_children(&sx)?;
                let (sx, rp) = ensure_r_namespace(&sx)?;
                let el = format!("<{pfx}legacyDrawing {rp}:id=\"{rid}\"/>");
                sheet_xml = Some(set_child(&sx, b"legacyDrawing", Some(el.as_bytes()))?.unwrap_or(sx));
            }
        }
        if let Some(r) = sheet_rels {
            self.pkg.write(&rels_path_for(&p.sheet_part), r);
        }
        if let Some(sx) = sheet_xml {
            self.pkg.write(&p.sheet_part, sx);
            self.loaded.remove(&si);
        }
        self.pkg.write("[Content_Types].xml", ct);
        Ok(old)
    }

    /// Delete the note on `cell`. Returns its text, or None if there was none. When the sheet's
    /// last note goes, the comments part goes too, and the VML part if it holds nothing else.
    pub fn remove_note(&mut self, sheet: &str, cell: CellRef) -> Result<Option<String>> {
        let (si, p) = self.note_parts(sheet)?;
        let Some(cp) = &p.comments else { return Ok(None) };
        let x = self.pkg.read(cp)?.unwrap_or_default();
        let (_, list) = parse_comments(&x)?;
        let Some(c) = list.iter().find(|c| c.at == cell) else { return Ok(None) };
        if self.threaded_cells(&p)?.contains(&cell) {
            return Err(Error::Refused(format!(
                "{}!{} has a threaded comment; delete it in Excel",
                sheet,
                cell.to_a1()
            )));
        }
        let old = c.text.clone();
        let mut ct = self.pkg.read("[Content_Types].xml")?.unwrap_or_default();
        let rels_path = rels_path_for(&p.sheet_part);
        let mut rels = self.pkg.read(&rels_path)?.unwrap_or_default();
        let mut sheet_xml = None;
        if list.len() == 1 {
            self.pkg.remove(cp);
            rels = drop_rel(&rels, &p.rels, &p.sheet_part, cp)?;
            if let Some(span) = find_override(&ct, cp)? {
                ct = splice(&ct, span.0, span.1, b"");
            }
        } else {
            self.pkg.write(cp, splice(&x, c.span.0, c.span.1, b""));
        }
        if let Some(vp) = &p.vml {
            if let Some(v) = self.pkg.read(vp)? {
                let v = match find_shape(&v, cell)? {
                    Some((s, e)) => splice(&v, s, e, b""),
                    None => v,
                };
                if count_shapes(&v)? == 0 {
                    self.pkg.remove(vp);
                    rels = drop_rel(&rels, &p.rels, &p.sheet_part, vp)?;
                    if let Some(span) = find_override(&ct, vp)? {
                        ct = splice(&ct, span.0, span.1, b"");
                    }
                    let sx = self.pkg.read(&p.sheet_part)?.unwrap_or_default();
                    sheet_xml = Some(set_child(&sx, b"legacyDrawing", None)?.unwrap_or(sx));
                } else {
                    self.pkg.write(vp, v);
                }
            }
        }
        if parse_rels(&rels)?.is_empty() {
            self.pkg.remove(&rels_path);
        } else {
            self.pkg.write(&rels_path, rels);
        }
        if let Some(sx) = sheet_xml {
            self.pkg.write(&p.sheet_part, sx);
            self.loaded.remove(&si);
        }
        self.pkg.write("[Content_Types].xml", ct);
        Ok(Some(old))
    }
}

struct Comment {
    at: CellRef,
    author: usize,
    text: String,
    span: (usize, usize),
}

/// Authors, and the comments with their spans.
fn parse_comments(x: &[u8]) -> Result<(Vec<String>, Vec<Comment>)> {
    let mut authors = vec![];
    let mut list = vec![];
    let mut tz = Tokenizer::new(x);
    while let Some(t) = tz.next_tok()? {
        match (t.kind, t.local(x)) {
            (TokKind::Start, b"author") => authors.push(collect_text(&mut tz, x, &[])?),
            (TokKind::Empty, b"author") => authors.push(String::new()),
            (TokKind::Start, b"comment") => {
                let at = t.attr(x, b"ref").and_then(|v| CellRef::parse(&unescape(v)).ok());
                let author =
                    t.attr(x, b"authorId").and_then(|v| std::str::from_utf8(v).ok()?.parse().ok()).unwrap_or(0);
                // Text runs only (<rPh> phonetic text is not shown).
                let text = collect_text(&mut tz, x, &[b"rPh"])?;
                if let Some(at) = at {
                    list.push(Comment { at, author, text, span: (t.start, tz.position()) });
                }
            }
            _ => {}
        }
    }
    Ok((authors, list))
}

fn comment_xml(p: &str, at: CellRef, author: usize, text: &str) -> String {
    format!(
        "<{p}comment ref=\"{}\" authorId=\"{author}\"><{p}text><{p}t xml:space=\"preserve\">{}</{p}t></{p}text></{p}comment>",
        at.to_a1(),
        escape_text(text)
    )
}

/// Add or replace the comment on `at` (in row-then-column order), adding the author if new.
fn upsert_comment(x: &[u8], at: CellRef, text: &str, author: &str) -> Result<(Vec<u8>, Option<String>)> {
    let (authors, list) = parse_comments(x)?;
    let (p, _, _) = root_children(x)?;
    let mut x = x.to_vec();
    let aid = match authors.iter().position(|a| a == author) {
        Some(i) => i,
        None => {
            let el = format!("<{p}author>{}</{p}author>", escape_text(author));
            let pos = match memchr::memmem::find(&x, format!("</{p}authors>").as_bytes()) {
                Some(pos) => pos,
                None => {
                    // <authors/> or none: write a full element before <commentList>.
                    let (_, kids, _) = root_children(&x)?;
                    if let Some(k) = kids.iter().find(|k| k.local == b"authors") {
                        x = splice(&x, k.start, k.end, format!("<{p}authors></{p}authors>").as_bytes());
                    } else {
                        let at = kids
                            .iter()
                            .find(|k| k.local == b"commentList")
                            .map(|k| k.start)
                            .ok_or_else(|| Error::Xml("comments part without <commentList>".into()))?;
                        x = splice(&x, at, at, format!("<{p}authors></{p}authors>").as_bytes());
                    }
                    memchr::memmem::find(&x, format!("</{p}authors>").as_bytes()).unwrap()
                }
            };
            x = splice(&x, pos, pos, el.as_bytes());
            authors.len()
        }
    };
    // Spans moved if an author was added: parse again.
    let (_, list2) = parse_comments(&x)?;
    let _ = list;
    let el = comment_xml(&p, at, aid, text);
    if let Some(c) = list2.iter().find(|c| c.at == at) {
        let old = c.text.clone();
        return Ok((splice(&x, c.span.0, c.span.1, el.as_bytes()), Some(old)));
    }
    let key = |c: &CellRef| (c.row, c.col);
    let pos = match list2.iter().find(|c| key(&c.at) > key(&at)) {
        Some(c) => c.span.0,
        None => match memchr::memmem::rfind(&x, format!("</{p}commentList>").as_bytes()) {
            Some(pos) => pos,
            None => {
                // <commentList/>: expand it.
                let (_, kids, _) = root_children(&x)?;
                let k = kids
                    .iter()
                    .find(|k| k.local == b"commentList")
                    .ok_or_else(|| Error::Xml("comments part without <commentList>".into()))?;
                let full = format!("<{p}commentList>{el}</{p}commentList>");
                return Ok((splice(&x, k.start, k.end, full.as_bytes()), None));
            }
        },
    };
    Ok((splice(&x, pos, pos, el.as_bytes()), None))
}

/// The `<v:shape>` holding the note for `at` (ObjectType Note, x:Row / x:Column 0-based).
fn find_shape(v: &[u8], at: CellRef) -> Result<Option<(usize, usize)>> {
    let mut tz = Tokenizer::new(v);
    while let Some(t) = tz.next_tok()? {
        if t.kind == TokKind::Start && t.local(v) == b"shape" {
            let start = t.start;
            let inner_start = t.end;
            let close = tz.skip_to_end()?;
            let end = tz.position();
            let inner = &v[inner_start..close];
            let (mut row, mut col, mut note) = (None, None, false);
            let mut it = Tokenizer::new(inner);
            while let Some(u) = it.next_tok()? {
                if u.kind != TokKind::Start {
                    continue;
                }
                match u.local(inner) {
                    b"ClientData" => note = u.attr(inner, b"ObjectType") == Some(b"Note"),
                    b"Row" => row = collect_text(&mut it, inner, &[])?.trim().parse::<u32>().ok(),
                    b"Column" => col = collect_text(&mut it, inner, &[])?.trim().parse::<u32>().ok(),
                    _ => {}
                }
            }
            if note && row == Some(at.row - 1) && col == Some(at.col - 1) {
                return Ok(Some((start, end)));
            }
        }
    }
    Ok(None)
}

fn count_shapes(v: &[u8]) -> Result<usize> {
    let mut n = 0;
    let mut tz = Tokenizer::new(v);
    while let Some(t) = tz.next_tok()? {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(v) == b"shape" {
            n += 1;
        }
    }
    Ok(n)
}

/// Shape-id blocks a VML part claims (`<o:idmap data="1,2">`).
fn vml_blocks(v: &[u8]) -> Vec<u32> {
    let mut out = vec![];
    let mut tz = Tokenizer::new(v);
    while let Ok(Some(t)) = tz.next_tok() {
        if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(v) == b"idmap" {
            if let Some(d) = t.attr(v, b"data") {
                out.extend(String::from_utf8_lossy(d).split(',').filter_map(|s| s.trim().parse::<u32>().ok()));
            }
        }
    }
    out
}

/// One more than the largest `_x0000_sN` shape id in the part (at least block*1024+1).
fn next_shape_id(v: &[u8], block: u32) -> u32 {
    let s = String::from_utf8_lossy(v);
    let max = s
        .match_indices("_x0000_s")
        .filter_map(|(i, m)| {
            let rest = &s[i + m.len()..];
            let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            n.parse::<u32>().ok()
        })
        .max();
    max.map(|m| m + 1).unwrap_or(block * 1024 + 1).max(block * 1024 + 1)
}

/// A hidden note box next to the cell, sized like Excel's default (about 3 columns by 4 rows).
fn shape_xml(at: CellRef, id: u32) -> String {
    let (r, c) = (at.row - 1, at.col - 1);
    format!(
        "<v:shape id=\"_x0000_s{id}\" type=\"#_x0000_t202\" style=\"position:absolute;margin-left:59.25pt;margin-top:1.5pt;width:108pt;height:59.25pt;z-index:{z};visibility:hidden\" fillcolor=\"#ffffe1\" o:insetmode=\"auto\"><v:fill color2=\"#ffffe1\"/><v:shadow on=\"t\" color=\"black\" obscured=\"t\"/><v:path o:connecttype=\"none\"/><v:textbox style=\"mso-direction-alt:auto\"><div style=\"text-align:left\"></div></v:textbox><x:ClientData ObjectType=\"Note\"><x:MoveWithCells/><x:SizeWithCells/><x:Anchor>{}, 15, {}, 10, {}, 15, {}, 4</x:Anchor><x:AutoFill>False</x:AutoFill><x:Row>{r}</x:Row><x:Column>{c}</x:Column></x:ClientData></v:shape>",
        c + 1,
        r.saturating_sub(1),
        c + 3,
        r + 3,
        z = id % 1024
    )
}

/// Remove the sheet relationship that targets `target`.
fn drop_rel(rels_xml: &[u8], rels: &[Relationship], sheet_part: &str, target: &str) -> Result<Vec<u8>> {
    let Some(id) = rels.iter().find(|r| !r.external && resolve_target(sheet_part, &r.target) == target).map(|r| &r.id)
    else {
        return Ok(rels_xml.to_vec());
    };
    let mut tz = Tokenizer::new(rels_xml);
    while let Some(t) = tz.next_tok()? {
        if matches!(t.kind, TokKind::Start | TokKind::Empty)
            && t.local(rels_xml) == b"Relationship"
            && t.attr(rels_xml, b"Id").map(|v| unescape(v)) == Some(escape(id))
        {
            let end = if t.kind == TokKind::Start {
                tz.skip_to_end()?;
                tz.position()
            } else {
                t.end
            };
            return Ok(splice(rels_xml, t.start, end, b""));
        }
    }
    Ok(rels_xml.to_vec())
}
