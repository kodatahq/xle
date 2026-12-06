//! Inserting pictures (Insert > Pictures): PNG, JPEG or GIF, anchored at a cell with a fixed
//! size (Excel's "move but don't size with cells"). New parts: the image under `xl/media/`,
//! and a drawing when the sheet has none. Existing parts change only where the picture is
//! registered: one anchor appended to the sheet's drawing and a relationship, or the sheet's
//! `<drawing>` and rels for a new drawing, plus `[Content_Types].xml`.

use crate::cellref::CellRef;
use crate::charts::ensure_r_namespace;
use crate::error::{Error, Result};
use crate::layout::{root_children, set_child};
use crate::rels::{parse_rels, rels_path_for, resolve_target};
use crate::sheets::{add_relationship, ensure_content_type, relative_path};
use crate::structure::splice;
use crate::workbook::{SheetKind, Workbook};
use crate::xml::{escape, TokKind, Tokenizer};

const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const CT_DRAWING: &str = "application/vnd.openxmlformats-officedocument.drawing+xml";
/// English Metric Units per pixel at 96 dpi.
pub const EMU_PER_PX: u64 = 9525;

/// Image format and pixel size read from the file header.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageInfo {
    pub ext: &'static str,
    pub content_type: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Recognise PNG, JPEG and GIF and read their pixel size. Anything else is refused.
pub fn image_info(b: &[u8]) -> Result<ImageInfo> {
    let be32 = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    if b.len() >= 24 && b.starts_with(b"\x89PNG\r\n\x1a\n") && &b[12..16] == b"IHDR" {
        return Ok(ImageInfo { ext: "png", content_type: "image/png", width: be32(16), height: be32(20) });
    }
    if b.len() >= 10 && (b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a")) {
        let w = u16::from_le_bytes([b[6], b[7]]) as u32;
        let h = u16::from_le_bytes([b[8], b[9]]) as u32;
        return Ok(ImageInfo { ext: "gif", content_type: "image/gif", width: w, height: h });
    }
    if b.len() >= 4 && b[0] == 0xFF && b[1] == 0xD8 {
        // Walk the segments to a start-of-frame marker (SOF0..SOF15 except DHT/JPG/DAC).
        let mut i = 2;
        while i + 9 < b.len() {
            if b[i] != 0xFF {
                i += 1;
                continue;
            }
            let m = b[i + 1];
            if m == 0xFF {
                i += 1;
                continue;
            }
            if matches!(m, 0xD8 | 0x01 | 0xD0..=0xD7) {
                i += 2;
                continue;
            }
            let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
            if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
                let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
                let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
                return Ok(ImageInfo { ext: "jpeg", content_type: "image/jpeg", width: w, height: h });
            }
            i += 2 + len;
        }
        return Err(Error::Refused("JPEG file without a frame header; it may be damaged".into()));
    }
    Err(Error::Refused("unsupported image: use PNG, JPEG or GIF".into()))
}

/// A picture to place.
#[derive(Debug, Clone)]
pub struct NewImage {
    pub bytes: Vec<u8>,
    pub at: CellRef,
    /// Size in pixels; the file's own size when None.
    pub size: Option<(u32, u32)>,
    pub name: Option<String>,
    /// Alternative text (accessibility).
    pub alt: Option<String>,
}

fn anchor_xml(p: &str, img: &NewImage, w: u32, h: u32, id: u32, rid: &str) -> String {
    let name = img.name.clone().unwrap_or_else(|| format!("Picture {id}"));
    let descr = img.alt.as_ref().map(|d| format!(" descr=\"{}\"", escape(d))).unwrap_or_default();
    let (cx, cy) = (w as u64 * EMU_PER_PX, h as u64 * EMU_PER_PX);
    format!(
        "<{p}oneCellAnchor><{p}from><{p}col>{}</{p}col><{p}colOff>0</{p}colOff><{p}row>{}</{p}row><{p}rowOff>0</{p}rowOff></{p}from><{p}ext cx=\"{cx}\" cy=\"{cy}\"/><{p}pic><{p}nvPicPr><{p}cNvPr id=\"{id}\" name=\"{}\"{descr}/><{p}cNvPicPr><a:picLocks xmlns:a=\"{NS_A}\" noChangeAspect=\"1\"/></{p}cNvPicPr></{p}nvPicPr><{p}blipFill><a:blip xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" r:embed=\"{rid}\"/><a:stretch xmlns:a=\"{NS_A}\"><a:fillRect/></a:stretch></{p}blipFill><{p}spPr><a:xfrm xmlns:a=\"{NS_A}\"><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom xmlns:a=\"{NS_A}\" prst=\"rect\"><a:avLst/></a:prstGeom></{p}spPr></{p}pic><{p}clientData/></{p}oneCellAnchor>",
        img.at.col - 1,
        img.at.row - 1,
        escape(&name)
    )
}

impl Workbook {
    /// Insert a picture on `sheet`. Returns (media part, width px, height px).
    pub fn add_image(&mut self, sheet: &str, img: &NewImage) -> Result<(String, u32, u32)> {
        let info = image_info(&img.bytes)?;
        let (w, h) = match img.size {
            Some((w, h)) => (w, h),
            None => (info.width, info.height),
        };
        if w == 0 || h == 0 || w > 20_000 || h > 20_000 {
            return Err(Error::Refused(format!("picture size {w}x{h} px: use 1 to 20000 pixels per side")));
        }
        self.flush()?;
        let si = self.sheet_idx(sheet)?;
        if self.sheets[si].kind != SheetKind::Worksheet {
            return Err(Error::NotAWorksheet(sheet.to_string()));
        }
        let part = self.sheets[si].part.clone().ok_or_else(|| Error::Package(format!("sheet {sheet} has no part")))?;
        let media = self.free_part("xl/media", "image", info.ext);
        self.pkg.write(&media, img.bytes.clone());
        let mut ct = self.pkg.read("[Content_Types].xml")?.unwrap_or_default();
        if let Some(n) = ensure_content_type(&ct, &media, info.content_type)? {
            ct = n;
        }
        let rels_path = rels_path_for(&part);
        let sheet_rels = self.pkg.read(&rels_path)?;
        let existing = match &sheet_rels {
            Some(x) => parse_rels(x)?
                .into_iter()
                .find(|r| !r.external && r.rel_type.ends_with("/drawing"))
                .map(|r| resolve_target(&part, &r.target)),
            None => None,
        };
        match existing {
            Some(drawing) => {
                let dx = self.pkg.read(&drawing)?.ok_or_else(|| {
                    Error::Refused(format!(
                        "sheet {sheet:?} refers to a drawing ({drawing}) that is missing from the file; open and save it in Excel to repair it first"
                    ))
                })?;
                let drels = rels_path_for(&drawing);
                let (nr, rid) = add_relationship(
                    self.pkg.read(&drels)?,
                    &format!("{NS_R}/image"),
                    &relative_path(&drawing, &media),
                    false,
                )?;
                let mut max_id = 1u32;
                let mut tz = Tokenizer::new(&dx);
                while let Some(t) = tz.next_tok()? {
                    if matches!(t.kind, TokKind::Start | TokKind::Empty) && t.local(&dx) == b"cNvPr" {
                        if let Some(v) =
                            t.attr(&dx, b"id").and_then(|v| std::str::from_utf8(v).ok()?.parse::<u32>().ok())
                        {
                            max_id = max_id.max(v);
                        }
                    }
                }
                let (p, _, close) = root_children(&dx)?;
                let el = anchor_xml(&p, img, w, h, max_id + 1, &rid);
                self.pkg.write(&drawing, splice(&dx, close, close, el.as_bytes()));
                self.pkg.write(&drels, nr);
            }
            None => {
                let drawing = self.free_part("xl/drawings", "drawing", "xml");
                let dxml = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<xdr:wsDr xmlns:xdr=\"{NS_XDR}\" xmlns:a=\"{NS_A}\">{}</xdr:wsDr>",
                    anchor_xml("xdr:", img, w, h, 2, "rId1")
                );
                let drels = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{NS_R}/image\" Target=\"{}\"/></Relationships>",
                    escape(&relative_path(&drawing, &media))
                );
                self.pkg.write(&drawing, dxml.into_bytes());
                self.pkg.write(&rels_path_for(&drawing), drels.into_bytes());
                if let Some(n) = ensure_content_type(&ct, &drawing, CT_DRAWING)? {
                    ct = n;
                }
                let (nr, rid) =
                    add_relationship(sheet_rels, &format!("{NS_R}/drawing"), &relative_path(&part, &drawing), false)?;
                self.pkg.write(&rels_path, nr);
                let sx = self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))?;
                let (p, _, _) = root_children(&sx)?;
                let (sx, rp) = ensure_r_namespace(&sx)?;
                let el = format!("<{p}drawing {rp}:id=\"{rid}\"/>");
                let nx = set_child(&sx, b"drawing", Some(el.as_bytes()))?.unwrap_or(sx);
                self.pkg.write(&part, nx);
                self.loaded.remove(&si);
            }
        }
        self.pkg.write("[Content_Types].xml", ct);
        Ok((media, w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 1, 44, 0, 0, 0, 100]);
        let i = image_info(&png).unwrap();
        assert_eq!((i.ext, i.width, i.height), ("png", 300, 100));
        let gif = b"GIF89a\x40\x00\x20\x00".to_vec();
        let i = image_info(&gif).unwrap();
        assert_eq!((i.ext, i.width, i.height), ("gif", 64, 32));
        // JPEG: SOI, APP0 (len 16), SOF0 with height 0x00F0, width 0x0140.
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        jpg.extend(vec![0u8; 14]);
        jpg.extend([0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0xF0, 0x01, 0x40, 0x03]);
        let i = image_info(&jpg).unwrap();
        assert_eq!((i.ext, i.width, i.height), ("jpeg", 320, 240));
        assert!(image_info(b"%PDF-1.4").is_err());
    }
}
