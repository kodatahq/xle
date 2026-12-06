//! Insert > Pictures: place a PNG, JPEG or GIF at a cell.

use crate::util::{err, quote_sheet, split_sheet, E, R};
use serde_json::{json, Value};
use xle_core::images::{image_info, NewImage};
use xle_core::CellRef;

pub struct ImageArgs<'a> {
    /// Top-left cell: `Sales!B2` or `B2` on `sheet`.
    pub at: &'a str,
    pub sheet: Option<&'a str>,
    /// Pixel size; with only one given, the other keeps the picture's proportions.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub name: Option<&'a str>,
    pub alt: Option<&'a str>,
}

/// Largest picture accepted (bytes).
pub const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;

pub fn insert_image(bytes: &[u8], image: &[u8], a: &ImageArgs) -> R<(Vec<u8>, Value)> {
    if image.len() > MAX_IMAGE_BYTES {
        return err(format!("the picture is {} MB; keep pictures under 20 MB", image.len() / (1024 * 1024)));
    }
    let info = image_info(image)?;
    let (sh, a1) = match split_sheet(a.at) {
        Some((s, c)) => (Some(s), c),
        None => (a.sheet.map(str::to_string), a.at.trim().to_string()),
    };
    let at = CellRef::parse(&a1.replace('$', ""))
        .map_err(|_| E(format!("{:?}: give the top-left cell of the picture, e.g. Sales!E2", a.at)))?;
    let mut wb = xle_core::Workbook::open(bytes.to_vec())?;
    let sheet = match sh {
        Some(s) => wb
            .sheet_names()
            .into_iter()
            .find(|x| x.eq_ignore_ascii_case(&s))
            .ok_or_else(|| E(format!("no sheet named {s:?}; sheets: {}", wb.sheet_names().join(", "))))?,
        None => crate::read::default_sheet(&wb)?,
    };
    let scale = |x: u32, from: u32, to: u32| ((x as f64) * (to as f64) / (from.max(1) as f64)).round().max(1.0) as u32;
    let size = match (a.width, a.height) {
        (Some(w), Some(h)) => Some((w, h)),
        (Some(w), None) => Some((w, scale(info.height, info.width, w))),
        (None, Some(h)) => Some((scale(info.width, info.height, h), h)),
        (None, None) => None,
    };
    let img =
        NewImage { bytes: image.to_vec(), at, size, name: a.name.map(str::to_string), alt: a.alt.map(str::to_string) };
    let (media, w, h) = wb.add_image(&sheet, &img)?;
    let out = wb.save()?;
    let line = format!(
        "picture ({}, {}x{} px) placed at {}!{} ({} x {} px shown){}",
        info.ext.to_uppercase(),
        info.width,
        info.height,
        quote_sheet(&sheet),
        at.to_a1(),
        w,
        h,
        a.alt.map(|t| format!("; alt text {t:?}")).unwrap_or_default()
    );
    Ok((
        out,
        json!({"layout": [line], "cells_set": 0, "changes": [], "settings_changed": ["drawing"], "image": {"sheet": sheet, "at": at.to_a1(), "width": w, "height": h, "media": media}}),
    ))
}
