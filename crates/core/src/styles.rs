//! Cell styles: reading `styles.xml` (fonts, fills, borders, number formats,
//! `cellXfs`, `dxfs`, named cell styles, theme colours) into plain
//! descriptions, and deriving new `cellXfs` records for basic formatting
//! (number format, bold, italic, fill, font colour).
//!
//! Writing is append-only: existing `numFmt`, `font`, `fill` and `xf` records
//! keep their index and bytes, so every cell that already points at them looks
//! the same. A derived record that already exists (byte for byte) is reused.

use crate::error::{Error, Result};
use crate::rels::{parse_rels, rels_path_for, resolve_target};
use crate::structure::splice;
use crate::workbook::Workbook;
use crate::xml::{escape, prefix_of, unescape, TokKind, Tokenizer};
use std::collections::HashMap;

/// A colour as stored: `rgb` (ARGB hex), `theme` index with `tint`, `indexed`
/// palette entry, or `auto`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Color {
    pub rgb: Option<String>,
    pub theme: Option<u32>,
    pub indexed: Option<u32>,
    pub tint: f64,
    pub auto: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FontInfo {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub size: Option<f64>,
    pub name: Option<String>,
    pub color: Option<Color>,
}

#[derive(Debug, Clone, Default)]
pub struct FillInfo {
    pub pattern: Option<String>,
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub gradient: bool,
}

#[derive(Debug, Clone, Default)]
pub struct XfInfo {
    pub num_fmt: u32,
    pub font: u32,
    pub fill: u32,
    pub border: u32,
    pub xf_id: u32,
    pub h_align: Option<String>,
    pub v_align: Option<String>,
    pub wrap: bool,
    pub indent: u32,
    pub rotation: u32,
    pub unlocked: bool,
}

#[derive(Debug, Clone, Default)]
pub struct DxfInfo {
    pub font: Option<FontInfo>,
    pub fill: Option<FillInfo>,
    pub num_fmt: Option<String>,
}

/// Parsed `styles.xml` (read-only view).
#[derive(Debug, Clone, Default)]
pub struct Styles {
    pub num_fmts: HashMap<u32, String>,
    pub fonts: Vec<FontInfo>,
    pub fills: Vec<FillInfo>,
    /// Per border record: (side, line style) for sides that have a line.
    pub borders: Vec<Vec<(String, String)>>,
    pub xfs: Vec<XfInfo>,
    pub dxfs: Vec<DxfInfo>,
    /// cellStyleXfs index -> named cell style ("Input", "Heading 1", …).
    pub style_names: HashMap<u32, String>,
    /// Theme colours by theme index (0 = lt1/background, 1 = dk1/text, …), `#RRGGBB`.
    pub theme: Vec<String>,
}

/// What a derived style changes on top of its base.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StyleChange {
    /// Number format code (`0.00%`, `yyyy-mm-dd`, `General`, …).
    pub num_fmt: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// `Some(Some(rgb))` solid fill, `Some(None)` no fill.
    pub fill: Option<Option<String>>,
    /// Font colour (RGB hex).
    pub font_color: Option<String>,
    /// Font size in points.
    pub font_size: Option<f64>,
    /// Font name (Calibri, Arial, …).
    pub font_name: Option<String>,
    pub underline: Option<bool>,
    /// Horizontal alignment: general, left, center, right, fill, justify, centerContinuous, distributed.
    pub h_align: Option<String>,
    /// Vertical alignment: top, center, bottom, justify, distributed.
    pub v_align: Option<String>,
    pub wrap: Option<bool>,
    /// Border on all four sides: `Some(Some((style, rgb)))` (style thin, medium,
    /// thick, dashed, dotted, double, hair), `Some(None)` no border.
    pub border: Option<Option<(String, Option<String>)>>,
    /// Sides `border` applies to (subset of left, right, top, bottom); empty
    /// means all four. Other sides keep the base style's lines.
    pub border_sides: Vec<String>,
}

impl StyleChange {
    pub fn is_empty(&self) -> bool {
        *self == StyleChange::default()
    }
}

/// Built-in number formats (ECMA-376 §18.8.30).
pub fn builtin_num_fmt(id: u32) -> Option<&'static str> {
    Some(match id {
        0 => "General",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => "mm-dd-yy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yy h:mm",
        37 => "#,##0 ;(#,##0)",
        38 => "#,##0 ;[Red](#,##0)",
        39 => "#,##0.00;(#,##0.00)",
        40 => "#,##0.00;[Red](#,##0.00)",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mmss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => return None,
    })
}

/// The legacy 64-colour palette (`indexed` colours).
const PALETTE: [u32; 64] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x000000, 0xFFFFFF, 0xFF0000,
    0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000, 0x008000, 0x000080, 0x808000, 0x800080, 0x008080,
    0xC0C0C0, 0x808080, 0x9999FF, 0x993366, 0xFFFFCC, 0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080,
    0xFF00FF, 0xFFFF00, 0x00FFFF, 0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99,
    0x99CCFF, 0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600, 0x666699,
    0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399, 0x333333,
];

/// Colour names accepted on input, besides hex.
pub fn parse_color(s: &str) -> Option<String> {
    let t = s.trim().trim_start_matches('#');
    let named = match t.to_ascii_lowercase().as_str() {
        "black" => Some("000000"),
        "white" => Some("FFFFFF"),
        "red" => Some("FF0000"),
        "green" => Some("00B050"),
        "blue" => Some("0070C0"),
        "yellow" => Some("FFFF00"),
        "orange" => Some("FFC000"),
        "gray" | "grey" => Some("808080"),
        "lightgray" | "lightgrey" => Some("D9D9D9"),
        "lightblue" => Some("DDEBF7"),
        "lightgreen" => Some("E2EFDA"),
        "lightyellow" => Some("FFF2CC"),
        "lightred" | "pink" => Some("FFC7CE"),
        "darkred" => Some("C00000"),
        "darkblue" => Some("002060"),
        "purple" => Some("7030A0"),
        _ => None,
    };
    if let Some(n) = named {
        return Some(format!("FF{n}"));
    }
    let ok = t.chars().all(|c| c.is_ascii_hexdigit());
    match t.len() {
        6 if ok => Some(format!("FF{}", t.to_ascii_uppercase())),
        8 if ok => Some(t.to_ascii_uppercase()),
        _ => None,
    }
}

fn attr_s(xml: &[u8], t: &crate::xml::Tok, k: &[u8]) -> Option<String> {
    t.attr(xml, k).map(|v| unescape(v).into_owned())
}

fn attr_u(xml: &[u8], t: &crate::xml::Tok, k: &[u8]) -> Option<u32> {
    t.attr(xml, k).and_then(|v| std::str::from_utf8(v).ok()?.trim().parse().ok())
}

fn is_on(xml: &[u8], t: &crate::xml::Tok) -> bool {
    !matches!(t.attr(xml, b"val"), Some(b"0") | Some(b"false"))
}

fn color_of(xml: &[u8], t: &crate::xml::Tok) -> Color {
    Color {
        rgb: attr_s(xml, t, b"rgb"),
        theme: attr_u(xml, t, b"theme"),
        indexed: attr_u(xml, t, b"indexed"),
        tint: attr_s(xml, t, b"tint").and_then(|v| v.parse().ok()).unwrap_or(0.0),
        auto: matches!(t.attr(xml, b"auto"), Some(b"1") | Some(b"true")),
    }
}

/// Parse a `<font>` element's children (tokenizer positioned after its open tag).
fn parse_font(tz: &mut Tokenizer, xml: &[u8], end_local: &[u8]) -> Result<FontInfo> {
    let mut f = FontInfo::default();
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start | TokKind::Empty => match t.local(xml) {
                b"b" => f.bold = is_on(xml, &t),
                b"i" => f.italic = is_on(xml, &t),
                b"strike" => f.strike = is_on(xml, &t),
                b"u" => f.underline = !matches!(t.attr(xml, b"val"), Some(b"none")),
                b"sz" => f.size = attr_s(xml, &t, b"val").and_then(|v| v.parse().ok()),
                b"name" | b"rFont" => f.name = attr_s(xml, &t, b"val"),
                b"color" => f.color = Some(color_of(xml, &t)),
                _ => {}
            },
            TokKind::End if t.local(xml) == end_local => break,
            _ => {}
        }
    }
    Ok(f)
}

fn parse_fill(tz: &mut Tokenizer, xml: &[u8]) -> Result<FillInfo> {
    let mut f = FillInfo::default();
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start | TokKind::Empty => match t.local(xml) {
                b"patternFill" => f.pattern = attr_s(xml, &t, b"patternType"),
                b"gradientFill" => f.gradient = true,
                b"fgColor" => f.fg = Some(color_of(xml, &t)),
                b"bgColor" => f.bg = Some(color_of(xml, &t)),
                _ => {}
            },
            TokKind::End if t.local(xml) == b"fill" => break,
            _ => {}
        }
    }
    Ok(f)
}

impl Styles {
    pub fn parse(xml: &[u8], theme: Option<&[u8]>) -> Result<Styles> {
        let mut s = Styles::default();
        let mut tz = Tokenizer::new(xml);
        let mut section: Vec<u8> = vec![];
        while let Some(t) = tz.next_tok()? {
            match t.kind {
                TokKind::Start | TokKind::Empty => {
                    let l = t.local(xml).to_vec();
                    match l.as_slice() {
                        b"numFmts" | b"fonts" | b"fills" | b"borders" | b"cellXfs" | b"cellStyleXfs" | b"dxfs"
                        | b"cellStyles" => {
                            if t.kind == TokKind::Start {
                                section = l.clone();
                            }
                        }
                        b"numFmt" if section == b"numFmts" => {
                            if let (Some(id), Some(code)) =
                                (attr_u(xml, &t, b"numFmtId"), attr_s(xml, &t, b"formatCode"))
                            {
                                s.num_fmts.insert(id, code);
                            }
                        }
                        b"font" if section == b"fonts" => {
                            s.fonts.push(if t.kind == TokKind::Start {
                                parse_font(&mut tz, xml, b"font")?
                            } else {
                                FontInfo::default()
                            });
                        }
                        b"fill" if section == b"fills" => {
                            s.fills.push(if t.kind == TokKind::Start {
                                parse_fill(&mut tz, xml)?
                            } else {
                                FillInfo::default()
                            });
                        }
                        b"border" if section == b"borders" => {
                            let mut sides = vec![];
                            if t.kind == TokKind::Start {
                                while let Some(u) = tz.next_tok()? {
                                    match u.kind {
                                        TokKind::Start | TokKind::Empty => {
                                            let side = String::from_utf8_lossy(u.local(xml)).into_owned();
                                            if let Some(st) = attr_s(xml, &u, b"style") {
                                                if st != "none"
                                                    && matches!(
                                                        side.as_str(),
                                                        "left" | "right" | "top" | "bottom" | "start" | "end"
                                                    )
                                                {
                                                    let side = match side.as_str() {
                                                        "start" => "left".to_string(),
                                                        "end" => "right".to_string(),
                                                        _ => side,
                                                    };
                                                    sides.push((side, st));
                                                }
                                            }
                                            if u.kind == TokKind::Start
                                                && u.local(xml) != b"left"
                                                && u.local(xml) != b"right"
                                                && u.local(xml) != b"top"
                                                && u.local(xml) != b"bottom"
                                                && u.local(xml) != b"start"
                                                && u.local(xml) != b"end"
                                            {
                                                tz.skip_to_end()?;
                                            }
                                        }
                                        TokKind::End if u.local(xml) == b"border" => break,
                                        _ => {}
                                    }
                                }
                            }
                            s.borders.push(sides);
                        }
                        b"xf" if section == b"cellXfs" || section == b"cellStyleXfs" => {
                            let mut x = XfInfo {
                                num_fmt: attr_u(xml, &t, b"numFmtId").unwrap_or(0),
                                font: attr_u(xml, &t, b"fontId").unwrap_or(0),
                                fill: attr_u(xml, &t, b"fillId").unwrap_or(0),
                                border: attr_u(xml, &t, b"borderId").unwrap_or(0),
                                xf_id: attr_u(xml, &t, b"xfId").unwrap_or(0),
                                ..Default::default()
                            };
                            if t.kind == TokKind::Start {
                                while let Some(u) = tz.next_tok()? {
                                    match u.kind {
                                        TokKind::Start | TokKind::Empty => match u.local(xml) {
                                            b"alignment" => {
                                                x.h_align = attr_s(xml, &u, b"horizontal");
                                                x.v_align = attr_s(xml, &u, b"vertical");
                                                x.wrap = matches!(u.attr(xml, b"wrapText"), Some(b"1") | Some(b"true"));
                                                x.indent = attr_u(xml, &u, b"indent").unwrap_or(0);
                                                x.rotation = attr_u(xml, &u, b"textRotation").unwrap_or(0);
                                            }
                                            b"protection" => {
                                                x.unlocked =
                                                    matches!(u.attr(xml, b"locked"), Some(b"0") | Some(b"false"))
                                            }
                                            _ => {}
                                        },
                                        TokKind::End if u.local(xml) == b"xf" => break,
                                        _ => {}
                                    }
                                }
                            }
                            if section == b"cellXfs" {
                                s.xfs.push(x);
                            }
                        }
                        b"cellStyle" if section == b"cellStyles" => {
                            if let (Some(id), Some(n)) = (attr_u(xml, &t, b"xfId"), attr_s(xml, &t, b"name")) {
                                s.style_names.entry(id).or_insert(n);
                            }
                        }
                        b"dxf" if section == b"dxfs" => {
                            let mut d = DxfInfo::default();
                            if t.kind == TokKind::Start {
                                while let Some(u) = tz.next_tok()? {
                                    match u.kind {
                                        TokKind::Start | TokKind::Empty => match u.local(xml) {
                                            b"font" if u.kind == TokKind::Start => {
                                                d.font = Some(parse_font(&mut tz, xml, b"font")?)
                                            }
                                            b"fill" if u.kind == TokKind::Start => {
                                                d.fill = Some(parse_fill(&mut tz, xml)?)
                                            }
                                            b"numFmt" => d.num_fmt = attr_s(xml, &u, b"formatCode"),
                                            _ => {}
                                        },
                                        TokKind::End if u.local(xml) == b"dxf" => break,
                                        _ => {}
                                    }
                                }
                            }
                            s.dxfs.push(d);
                        }
                        _ => {}
                    }
                }
                TokKind::End if t.local(xml) == section.as_slice() => section.clear(),
                _ => {}
            }
        }
        if let Some(th) = theme {
            s.theme = parse_theme(th);
        }
        Ok(s)
    }

    pub fn num_fmt_code(&self, id: u32) -> Option<String> {
        self.num_fmts.get(&id).cloned().or_else(|| builtin_num_fmt(id).map(str::to_string))
    }

    /// `#RRGGBB` for a colour, resolving theme and indexed colours and tint.
    pub fn color_hex(&self, c: &Color) -> Option<String> {
        if c.auto {
            return None;
        }
        let base = if let Some(rgb) = &c.rgb {
            let h = rgb.trim_start_matches('#');
            let h = if h.len() == 8 { &h[2..] } else { h };
            u32::from_str_radix(h, 16).ok()?
        } else if let Some(t) = c.theme {
            u32::from_str_radix(self.theme.get(t as usize)?.trim_start_matches('#'), 16).ok()?
        } else {
            *PALETTE.get(c.indexed? as usize)?
        };
        let base = if c.tint != 0.0 { apply_tint(base, c.tint) } else { base };
        Some(format!("#{base:06X}"))
    }

    fn font_parts(&self, f: &FontInfo, default: Option<&FontInfo>, out: &mut Vec<String>) {
        if f.bold {
            out.push("bold".into());
        }
        if f.italic {
            out.push("italic".into());
        }
        if f.underline {
            out.push("underline".into());
        }
        if f.strike {
            out.push("strikethrough".into());
        }
        if let Some(sz) = f.size {
            if default.and_then(|d| d.size) != Some(sz) {
                out.push(format!("size {sz}"));
            }
        }
        if let Some(n) = &f.name {
            if default.and_then(|d| d.name.as_ref()) != Some(n) && default.is_some() {
                out.push(format!("font {n}"));
            }
        }
        if let Some(c) = f.color.as_ref().and_then(|c| self.color_hex(c)) {
            let def = default.and_then(|d| d.color.as_ref()).and_then(|c| self.color_hex(c));
            if Some(&c) != def.as_ref() && !(def.is_none() && c == "#000000") {
                out.push(format!("color {c}"));
            }
        }
    }

    fn fill_parts(&self, f: &FillInfo, out: &mut Vec<String>) {
        if f.gradient {
            out.push("gradient fill".into());
            return;
        }
        match f.pattern.as_deref() {
            None | Some("none") => {}
            Some("solid") => {
                let c =
                    f.fg.as_ref()
                        .and_then(|c| self.color_hex(c))
                        .or_else(|| f.bg.as_ref().and_then(|c| self.color_hex(c)));
                out.push(match c {
                    Some(c) => format!("fill {c}"),
                    None => "fill".into(),
                });
            }
            Some(p) => {
                let c = f.fg.as_ref().and_then(|c| self.color_hex(c)).map(|c| format!(" {c}")).unwrap_or_default();
                out.push(format!("fill pattern {p}{c}"));
            }
        }
    }

    /// Short description of a cell style ("bold", "fill #FFFF00", "format 0.00%", …);
    /// empty for the default look.
    pub fn describe_xf(&self, i: u32) -> Vec<String> {
        let mut out = vec![];
        let Some(x) = self.xfs.get(i as usize) else { return out };
        if x.xf_id != 0 {
            if let Some(n) = self.style_names.get(&x.xf_id) {
                out.push(format!("style {n:?}"));
            }
        }
        if x.num_fmt != 0 {
            if let Some(c) = self.num_fmt_code(x.num_fmt) {
                if c != "General" {
                    out.push(format!("format {c}"));
                }
            }
        }
        if let Some(f) = self.fonts.get(x.font as usize) {
            self.font_parts(f, self.fonts.first(), &mut out);
        }
        if let Some(f) = self.fills.get(x.fill as usize) {
            self.fill_parts(f, &mut out);
        }
        if let Some(b) = self.borders.get(x.border as usize) {
            if !b.is_empty() {
                let all4 = b.len() == 4 && b.iter().all(|(_, s)| *s == b[0].1);
                if all4 {
                    out.push(format!("border {}", b[0].1));
                } else {
                    let l: Vec<String> = b.iter().map(|(s, st)| format!("{s} {st}")).collect();
                    out.push(format!("border {}", l.join(" ")));
                }
            }
        }
        if let Some(h) = x.h_align.as_deref().filter(|h| *h != "general") {
            out.push(format!("align {h}"));
        }
        if let Some(v) = x.v_align.as_deref().filter(|v| *v != "bottom") {
            out.push(format!("valign {v}"));
        }
        if x.wrap {
            out.push("wrap".into());
        }
        if x.indent > 0 {
            out.push(format!("indent {}", x.indent));
        }
        if x.rotation > 0 {
            out.push(format!("rotated {}", x.rotation));
        }
        if x.unlocked {
            out.push("unlocked".into());
        }
        out
    }

    /// Description of a differential format (conditional formatting result).
    pub fn describe_dxf(&self, i: u32) -> Vec<String> {
        let mut out = vec![];
        let Some(d) = self.dxfs.get(i as usize) else { return out };
        if let Some(c) = &d.num_fmt {
            out.push(format!("format {c}"));
        }
        if let Some(f) = &d.font {
            self.font_parts(f, None, &mut out);
        }
        if let Some(f) = &d.fill {
            // In a dxf, a solid fill's colour is usually in bgColor.
            let mut f = f.clone();
            if f.pattern.is_none() && (f.bg.is_some() || f.fg.is_some()) {
                f.pattern = Some("solid".into());
                if f.bg.is_some() {
                    f.fg = f.bg.clone();
                }
            } else if f.pattern.as_deref() == Some("solid") && f.bg.is_some() && f.fg.is_none() {
                f.fg = f.bg.clone();
            }
            self.fill_parts(&f, &mut out);
        }
        out
    }
}

fn apply_tint(rgb: u32, tint: f64) -> u32 {
    let (r, g, b) = ((rgb >> 16) as f64 / 255.0, ((rgb >> 8) & 255) as f64 / 255.0, (rgb & 255) as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let mut l = (max + min) / 2.0;
    let (h, s) = if max == min {
        (0.0, 0.0)
    } else {
        let d = max - min;
        let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
        let h = if max == r {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        } / 6.0;
        (h, s)
    };
    l = if tint < 0.0 { l * (1.0 + tint) } else { l * (1.0 - tint) + tint };
    let hue = |p: f64, q: f64, mut t: f64| {
        if t < 0.0 {
            t += 1.0
        }
        if t > 1.0 {
            t -= 1.0
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let (r, g, b) = if s == 0.0 {
        (l, l, l)
    } else {
        let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
        let p = 2.0 * l - q;
        (hue(p, q, h + 1.0 / 3.0), hue(p, q, h), hue(p, q, h - 1.0 / 3.0))
    };
    let c = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u32;
    (c(r) << 16) | (c(g) << 8) | c(b)
}

/// Theme colours in theme-index order (lt1, dk1, lt2, dk2, accent1…6, hlink, folHlink).
fn parse_theme(xml: &[u8]) -> Vec<String> {
    let mut scheme: Vec<(String, String)> = vec![];
    let mut tz = Tokenizer::new(xml);
    let mut in_scheme = false;
    let mut current: Option<String> = None;
    while let Ok(Some(t)) = tz.next_tok() {
        match t.kind {
            TokKind::Start | TokKind::Empty => {
                let l = t.local(xml);
                if l == b"clrScheme" {
                    in_scheme = t.kind == TokKind::Start;
                } else if in_scheme {
                    match l {
                        b"srgbClr" => {
                            if let (Some(c), Some(v)) = (&current, attr_s(xml, &t, b"val")) {
                                scheme.push((c.clone(), v));
                                current = None;
                            }
                        }
                        b"sysClr" => {
                            if let (Some(c), Some(v)) =
                                (&current, attr_s(xml, &t, b"lastClr").or_else(|| attr_s(xml, &t, b"val")))
                            {
                                let v = if v.len() == 6 {
                                    v
                                } else if v == "windowText" {
                                    "000000".into()
                                } else {
                                    "FFFFFF".into()
                                };
                                scheme.push((c.clone(), v));
                                current = None;
                            }
                        }
                        other if t.kind == TokKind::Start => {
                            current = Some(String::from_utf8_lossy(other).into_owned())
                        }
                        _ => {}
                    }
                }
            }
            TokKind::End if t.local(xml) == b"clrScheme" => break,
            _ => {}
        }
    }
    let get = |n: &str| scheme.iter().find(|(k, _)| k == n).map(|(_, v)| format!("#{}", v.to_ascii_uppercase()));
    ["lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"]
        .iter()
        .map(|n| get(n).unwrap_or_else(|| "#000000".into()))
        .collect()
}

// ------------------------------------------------------------------ writing

/// A direct child section of `<styleSheet>` and its direct children.
struct Section {
    open_start: usize,
    open_end: usize,
    empty: bool,
    close_start: usize,
    items: Vec<(usize, usize)>,
    prefix: String,
    qname: String,
}

fn find_section(xml: &[u8], name: &[u8]) -> Result<Option<Section>> {
    let mut tz = Tokenizer::new(xml);
    let mut depth = 0usize;
    while let Some(t) = tz.next_tok()? {
        match t.kind {
            TokKind::Start | TokKind::Empty => {
                if depth == 1 && t.local(xml) == name {
                    let prefix = String::from_utf8_lossy(prefix_of(t.qname(xml))).into_owned();
                    let qname = String::from_utf8_lossy(t.qname(xml)).into_owned();
                    if t.kind == TokKind::Empty {
                        return Ok(Some(Section {
                            open_start: t.start,
                            open_end: t.end,
                            empty: true,
                            close_start: t.end,
                            items: vec![],
                            prefix,
                            qname,
                        }));
                    }
                    let mut items = vec![];
                    loop {
                        let Some(u) = tz.next_tok()? else { return Err(Error::Xml("unclosed styles section".into())) };
                        match u.kind {
                            TokKind::Start => {
                                tz.skip_to_end()?;
                                items.push((u.start, tz.position()));
                            }
                            TokKind::Empty => items.push((u.start, u.end)),
                            TokKind::End => {
                                return Ok(Some(Section {
                                    open_start: t.start,
                                    open_end: t.end,
                                    empty: false,
                                    close_start: u.start,
                                    items,
                                    prefix,
                                    qname,
                                }))
                            }
                            _ => {}
                        }
                    }
                }
                if t.kind == TokKind::Start {
                    depth += 1;
                }
            }
            TokKind::End => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(None)
}

/// Rewrite an element's open tag: set (or add) attributes, keep the rest.
fn set_attrs(el: &[u8], sets: &[(&str, String)]) -> Result<Vec<u8>> {
    let mut tz = Tokenizer::new(el);
    let t = tz.next_tok()?.ok_or_else(|| Error::Xml("empty element".into()))?;
    let q = String::from_utf8_lossy(t.qname(el)).into_owned();
    let mut attrs: Vec<(String, String)> = t
        .attrs(el)
        .map(|(k, v)| (String::from_utf8_lossy(k).into_owned(), String::from_utf8_lossy(v).into_owned()))
        .collect();
    for (k, v) in sets {
        match attrs.iter_mut().find(|(a, _)| a == k) {
            Some(a) => a.1 = escape(v).into_owned(),
            None => attrs.push((k.to_string(), escape(v).into_owned())),
        }
    }
    let mut s = format!("<{q}");
    for (k, v) in &attrs {
        s.push_str(&format!(" {k}=\"{v}\""));
    }
    let mut out = s.into_bytes();
    if t.kind == TokKind::Empty {
        out.extend_from_slice(b"/>");
    } else {
        out.push(b'>');
        out.extend_from_slice(&el[t.end..]);
    }
    Ok(out)
}

/// Order of children in a `<font>` as Excel writes them.
const FONT_ORDER: &[&[u8]] = &[
    b"b",
    b"i",
    b"strike",
    b"condense",
    b"extend",
    b"outline",
    b"shadow",
    b"u",
    b"vertAlign",
    b"sz",
    b"color",
    b"name",
    b"family",
    b"charset",
    b"scheme",
];

/// A font element derived from `base` with bold/italic/colour changed.
fn derive_font(base: &[u8], ch: &StyleChange, prefix: &str) -> Result<Vec<u8>> {
    let mut tz = Tokenizer::new(base);
    let open = tz.next_tok()?.ok_or_else(|| Error::Xml("empty font".into()))?;
    let mut kids: Vec<(Vec<u8>, Vec<u8>)> = vec![]; // (local, bytes)
    if open.kind == TokKind::Start {
        while let Some(t) = tz.next_tok()? {
            match t.kind {
                TokKind::Start => {
                    tz.skip_to_end()?;
                    kids.push((t.local(base).to_vec(), base[t.start..tz.position()].to_vec()));
                }
                TokKind::Empty => kids.push((t.local(base).to_vec(), base[t.start..t.end].to_vec())),
                TokKind::End => break,
                _ => {}
            }
        }
    }
    let mut set = |name: &[u8], el: Option<String>| {
        kids.retain(|(l, _)| l != name);
        if let Some(e) = el {
            kids.push((name.to_vec(), e.into_bytes()));
        }
    };
    if let Some(b) = ch.bold {
        set(b"b", b.then(|| format!("<{prefix}b/>")));
    }
    if let Some(i) = ch.italic {
        set(b"i", i.then(|| format!("<{prefix}i/>")));
    }
    if let Some(c) = &ch.font_color {
        set(b"color", Some(format!("<{prefix}color rgb=\"{}\"/>", escape(c))));
    }
    if let Some(u) = ch.underline {
        set(b"u", u.then(|| format!("<{prefix}u/>")));
    }
    if let Some(sz) = ch.font_size {
        let v = format!("{sz}");
        set(b"sz", Some(format!("<{prefix}sz val=\"{v}\"/>")));
    }
    if let Some(n) = &ch.font_name {
        set(b"name", Some(format!("<{prefix}name val=\"{}\"/>", escape(n))));
        // A theme font scheme overrides the name; family and charset belong to the old font.
        set(b"scheme", None);
        set(b"family", None);
        set(b"charset", None);
    }
    kids.sort_by_key(|(l, _)| FONT_ORDER.iter().position(|x| *x == l.as_slice()).unwrap_or(FONT_ORDER.len()));
    let q = String::from_utf8_lossy(open.qname(base)).into_owned();
    let mut out = base[open.start..open.end].to_vec();
    if open.kind == TokKind::Empty {
        // `<font/>` -> `<font>`
        out = format!("<{q}>").into_bytes();
    }
    for (_, k) in kids {
        out.extend(k);
    }
    out.extend(format!("</{q}>").into_bytes());
    Ok(out)
}

impl Workbook {
    /// Path of the styles part, if the workbook has one.
    pub fn styles_part(&mut self) -> Result<Option<String>> {
        let rels = parse_rels(&self.pkg.read(&rels_path_for(&self.wb_part))?.unwrap_or_default())?;
        Ok(rels
            .iter()
            .find(|r| r.rel_type.ends_with("/styles") && !r.external)
            .map(|r| resolve_target(&self.wb_part, &r.target)))
    }

    /// Parsed styles (pending style additions included).
    pub fn styles(&mut self) -> Result<Styles> {
        let Some(p) = self.styles_part()? else { return Ok(Styles::default()) };
        let xml = self.pkg.read(&p)?.unwrap_or_default();
        let rels = parse_rels(&self.pkg.read(&rels_path_for(&self.wb_part))?.unwrap_or_default())?;
        let theme = match rels.iter().find(|r| r.rel_type.ends_with("/theme") && !r.external) {
            Some(r) => self.pkg.read(&resolve_target(&self.wb_part, &r.target))?,
            None => None,
        };
        Styles::parse(&xml, theme.as_deref())
    }

    /// Index of a `cellXfs` record that looks like `base` with `ch` applied,
    /// appending records to styles.xml when needed (existing ones never change).
    pub fn derive_style(&mut self, base: u32, ch: &StyleChange) -> Result<u32> {
        let part = self.styles_part()?.ok_or_else(|| {
            Error::Refused("this workbook has no styles part; formatting cannot be added safely".into())
        })?;
        let mut xml = self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))?;
        let xfs = find_section(&xml, b"cellXfs")?.ok_or_else(|| Error::Refused("styles.xml has no cellXfs".into()))?;
        if ch.is_empty() {
            return if (base as usize) < xfs.items.len() {
                Ok(base)
            } else {
                Err(Error::InvalidRef(format!("style {base} does not exist")))
            };
        }
        let base_el = {
            let (s, e) = *xfs
                .items
                .get(base as usize)
                .or(xfs.items.first())
                .ok_or_else(|| Error::Refused("styles.xml has no cell formats".into()))?;
            xml[s..e].to_vec()
        };
        let base_info = {
            let mut tz = Tokenizer::new(&base_el);
            let t = tz.next_tok()?.ok_or_else(|| Error::Xml("xf".into()))?;
            (attr_u(&base_el, &t, b"fontId").unwrap_or(0), attr_u(&base_el, &t, b"fillId").unwrap_or(0))
        };
        let mut sets: Vec<(&str, String)> = vec![];
        // Number format.
        if let Some(code) = &ch.num_fmt {
            let st = Styles::parse(&xml, None)?;
            let id = if code.eq_ignore_ascii_case("general") {
                0
            } else if let Some(id) = (0..=49).find(|i| builtin_num_fmt(*i) == Some(code.as_str())) {
                id
            } else if let Some((id, _)) = st.num_fmts.iter().filter(|(_, c)| *c == code).min_by_key(|(id, _)| **id) {
                *id
            } else {
                let id = st.num_fmts.keys().copied().max().unwrap_or(163).max(163) + 1;
                xml = append_item(&xml, b"numFmts", |p| {
                    format!("<{p}numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>", escape(code)).into_bytes()
                })?
                .0;
                id
            };
            sets.push(("numFmtId", id.to_string()));
            sets.push(("applyNumberFormat", "1".into()));
        }
        // Font.
        if ch.bold.is_some()
            || ch.italic.is_some()
            || ch.font_color.is_some()
            || ch.font_size.is_some()
            || ch.font_name.is_some()
            || ch.underline.is_some()
        {
            let fonts =
                find_section(&xml, b"fonts")?.ok_or_else(|| Error::Refused("styles.xml has no fonts".into()))?;
            let (s, e) = *fonts
                .items
                .get(base_info.0 as usize)
                .or(fonts.items.first())
                .ok_or_else(|| Error::Refused("styles.xml has no fonts".into()))?;
            let nf = derive_font(&xml[s..e], ch, &fonts.prefix)?;
            let (x2, id) = find_or_append(&xml, b"fonts", nf)?;
            xml = x2;
            sets.push(("fontId", id.to_string()));
            sets.push(("applyFont", "1".into()));
        }
        // Fill.
        if let Some(fill) = &ch.fill {
            let fills =
                find_section(&xml, b"fills")?.ok_or_else(|| Error::Refused("styles.xml has no fills".into()))?;
            let p = fills.prefix.clone();
            let nf = match fill {
                Some(rgb) => format!(
                    "<{p}fill><{p}patternFill patternType=\"solid\"><{p}fgColor rgb=\"{}\"/><{p}bgColor indexed=\"64\"/></{p}patternFill></{p}fill>",
                    escape(rgb)
                ),
                None => format!("<{p}fill><{p}patternFill patternType=\"none\"/></{p}fill>"),
            };
            let none_first = fill.is_none()
                && Styles::parse(&xml, None)?
                    .fills
                    .first()
                    .is_some_and(|f| matches!(f.pattern.as_deref(), None | Some("none")) && !f.gradient);
            let id = if none_first {
                0
            } else {
                let (x2, id) = find_or_append(&xml, b"fills", nf.into_bytes())?;
                xml = x2;
                id
            };
            let _ = base_info.1;
            sets.push(("fillId", id.to_string()));
            sets.push(("applyFill", "1".into()));
        }
        // Border.
        if let Some(b) = &ch.border {
            let borders =
                find_section(&xml, b"borders")?.ok_or_else(|| Error::Refused("styles.xml has no borders".into()))?;
            let p = borders.prefix.clone();
            let base_border = {
                let mut tz = Tokenizer::new(&base_el);
                let t = tz.next_tok()?.ok_or_else(|| Error::Xml("xf".into()))?;
                attr_u(&base_el, &t, b"borderId").unwrap_or(0)
            };
            let side = |name: &str| -> String {
                let on = ch.border_sides.is_empty() || ch.border_sides.iter().any(|x| x == name);
                match (b, on) {
                    (Some((st, color)), true) => {
                        let c = color
                            .as_ref()
                            .map(|c| format!("<{p}color rgb=\"{}\"/>", escape(c)))
                            .unwrap_or_else(|| format!("<{p}color auto=\"1\"/>"));
                        format!("<{p}{name} style=\"{}\">{c}</{p}{name}>", escape(st))
                    }
                    _ => {
                        // Keep the base border's side when only some sides change.
                        if b.is_some() && !on {
                            if let Some((s0, e0)) = borders.items.get(base_border as usize) {
                                if let Some(x) = child_el(&xml[*s0..*e0], name.as_bytes()) {
                                    return String::from_utf8_lossy(&x).into_owned();
                                }
                            }
                        }
                        format!("<{p}{name}/>")
                    }
                }
            };
            let nb = format!(
                "<{p}border>{}{}{}{}<{p}diagonal/></{p}border>",
                side("left"),
                side("right"),
                side("top"),
                side("bottom")
            );
            let (x2, id) = find_or_append(&xml, b"borders", nb.into_bytes())?;
            xml = x2;
            sets.push(("borderId", id.to_string()));
            sets.push(("applyBorder", "1".into()));
        }
        let mut new_xf = set_attrs(&base_el, &sets)?;
        if ch.h_align.is_some() || ch.v_align.is_some() || ch.wrap.is_some() {
            let xfs_prefix = xfs.prefix.clone();
            new_xf = set_alignment(&new_xf, &xfs_prefix, ch)?;
        }
        let (x2, id) = find_or_append(&xml, b"cellXfs", new_xf)?;
        self.pkg.write(&part, x2);
        self.xf_count = None;
        Ok(id)
    }

    /// Index of a differential format (`dxfs`, used by conditional formats)
    /// with this font colour, bold/italic and fill, appended if needed.
    pub fn add_dxf(&mut self, font_color: Option<&str>, bold: bool, italic: bool, fill: Option<&str>) -> Result<u32> {
        let part = self.styles_part()?.ok_or_else(|| {
            Error::Refused("this workbook has no styles part; formatting cannot be added safely".into())
        })?;
        let xml = self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))?;
        let p = String::from_utf8_lossy(&root_prefix(&xml)).into_owned();
        let mut d = format!("<{p}dxf>");
        if font_color.is_some() || bold || italic {
            d.push_str(&format!("<{p}font>"));
            if bold {
                d.push_str(&format!("<{p}b/>"));
            }
            if italic {
                d.push_str(&format!("<{p}i/>"));
            }
            if let Some(c) = font_color {
                d.push_str(&format!("<{p}color rgb=\"{}\"/>", escape(c)));
            }
            d.push_str(&format!("</{p}font>"));
        }
        if let Some(f) = fill {
            d.push_str(&format!(
                "<{p}fill><{p}patternFill patternType=\"solid\"><{p}fgColor rgb=\"{0}\"/><{p}bgColor rgb=\"{0}\"/></{p}patternFill></{p}fill>",
                escape(f)
            ));
        }
        d.push_str(&format!("</{p}dxf>"));
        let xml = if find_section(&xml, b"dxfs")?.is_none() {
            // Create <dxfs/> where the schema puts it: after cellStyles (else cellXfs).
            let after = find_section(&xml, b"cellStyles")?
                .or(find_section(&xml, b"cellXfs")?)
                .ok_or_else(|| Error::Refused("styles.xml has no cellXfs".into()))?;
            let end = if after.empty {
                after.open_end
            } else {
                xml[after.close_start..]
                    .iter()
                    .position(|c| *c == b'>')
                    .map(|i| after.close_start + i + 1)
                    .unwrap_or(xml.len())
            };
            splice(&xml, end, end, format!("<{p}dxfs count=\"0\"/>").as_bytes())
        } else {
            xml
        };
        let (x2, id) = find_or_append(&xml, b"dxfs", d.into_bytes())?;
        self.pkg.write(&part, x2);
        Ok(id)
    }

    /// The style a cell shows (its own, else its row's or column's default).
    pub fn effective_style(&mut self, sheet: &str, reference: &str) -> Result<Option<u32>> {
        let at = crate::cellref::CellRef::parse(reference)?;
        Ok(self.index(sheet)?.effective_style(at))
    }

    /// Point a cell at `cellXfs` record `xf`, keeping its value and formula.
    /// An empty cell is created if needed.
    pub fn set_style(&mut self, sheet: &str, reference: &str, xf: u32) -> Result<()> {
        let at = crate::cellref::CellRef::parse(reference)?;
        let n = match self.xf_count {
            Some(n) => n,
            None => {
                let part = self.styles_part()?;
                let xml = match part {
                    Some(p) => self.pkg.read(&p)?.unwrap_or_default(),
                    None => vec![],
                };
                let n = find_section(&xml, b"cellXfs")?.map(|s| s.items.len() as u32).unwrap_or(0);
                self.xf_count = Some(n);
                n
            }
        };
        if xf >= n {
            return Err(Error::InvalidRef(format!("style {xf} does not exist (the workbook has {n})")));
        }
        self.index(sheet)?.restyle.insert(at, xf);
        Ok(())
    }
}

const SECTIONS: &[&[u8]] = &[
    b"numFmts",
    b"fonts",
    b"fills",
    b"borders",
    b"cellStyleXfs",
    b"cellXfs",
    b"cellStyles",
    b"dxfs",
    b"tableStyles",
    b"colors",
];

/// If `b` is `a` with style records only appended (existing records and the
/// rest of the part unchanged, apart from `count` attributes), the records
/// added per section, e.g. `[("cellXfs", 2), ("fonts", 1)]`.
pub fn appended_only(a: &[u8], b: &[u8]) -> Option<Vec<(String, usize)>> {
    fn without_count(open: &[u8]) -> Vec<u8> {
        // `<dxfs count="0"/>` that received items is written `<dxfs count="1">`.
        let open: Vec<u8> = match open.strip_suffix(b"/>") {
            Some(x) => [x.trim_ascii_end(), b">"].concat(),
            None => open.to_vec(),
        };
        let open = open.as_slice();
        let mut tz = Tokenizer::new(open);
        let Ok(Some(t)) = tz.next_tok() else { return open.to_vec() };
        match t.attr(open, b"count") {
            Some(v) => {
                let o = v.as_ptr() as usize - open.as_ptr() as usize;
                // Drop ` count="N"`.
                let start = open[..o].iter().rposition(|c| *c == b'c').unwrap_or(o).saturating_sub(1);
                let mut x = open[..start].to_vec();
                x.extend_from_slice(&open[o + v.len() + 1..]);
                x
            }
            None => open.to_vec(),
        }
    }
    let mut added = vec![];
    let mut sp_a: Vec<(usize, usize, Vec<u8>)> = vec![];
    let mut sp_b: Vec<(usize, usize, Vec<u8>)> = vec![];
    for name in SECTIONS {
        let sa = find_section(a, name).ok()?;
        let sb = find_section(b, name).ok()?;
        let end = |x: &[u8], s: &Section| -> usize {
            if s.empty {
                s.open_end
            } else {
                x[s.close_start..].iter().position(|c| *c == b'>').map(|p| s.close_start + p + 1).unwrap_or(x.len())
            }
        };
        match (sa, sb) {
            (None, None) => {}
            (None, Some(y)) => {
                if *name != b"numFmts" && *name != b"dxfs" {
                    return None;
                }
                added.push((String::from_utf8_lossy(name).into_owned(), y.items.len()));
                sp_b.push((y.open_start, end(b, &y), vec![]));
            }
            (Some(_), None) => return None,
            (Some(x), Some(y)) => {
                if y.items.len() < x.items.len()
                    || x.items.iter().zip(&y.items).any(|((s1, e1), (s2, e2))| a[*s1..*e1] != b[*s2..*e2])
                    || without_count(&a[x.open_start..x.open_end]) != without_count(&b[y.open_start..y.open_end])
                {
                    return None;
                }
                if y.items.len() > x.items.len() {
                    added.push((String::from_utf8_lossy(name).into_owned(), y.items.len() - x.items.len()));
                }
                let marker = format!("<!--{}-->", String::from_utf8_lossy(name)).into_bytes();
                sp_a.push((x.open_start, end(a, &x), marker.clone()));
                sp_b.push((y.open_start, end(b, &y), marker));
            }
        }
    }
    (crate::structure::apply_splices(a, sp_a) == crate::structure::apply_splices(b, sp_b)).then_some(added)
}

/// Return the index of an item equal to `item` in section `name`, appending it if absent.
fn find_or_append(xml: &[u8], name: &[u8], item: Vec<u8>) -> Result<(Vec<u8>, u32)> {
    if let Some(sec) = find_section(xml, name)? {
        if let Some(i) = sec.items.iter().position(|(s, e)| xml[*s..*e] == item[..]) {
            return Ok((xml.to_vec(), i as u32));
        }
    }
    append_item(xml, name, |_| item.clone())
}

/// Append an item to section `name` (created before `<fonts>` for numFmts),
/// updating its `count`. Returns the new XML and the item's index.
fn append_item(xml: &[u8], name: &[u8], make: impl Fn(&str) -> Vec<u8>) -> Result<(Vec<u8>, u32)> {
    match find_section(xml, name)? {
        Some(sec) => {
            let n = sec.items.len() as u32;
            let item = make(&sec.prefix);
            let (mut out, close) = if sec.empty {
                // `<numFmts/>` -> `<numFmts>item</numFmts>`
                let q = &sec.qname;
                let open = &xml[sec.open_start..sec.open_end - 2];
                let mut rep = open.to_vec();
                rep.push(b'>');
                rep.extend(&item);
                rep.extend(format!("</{q}>").into_bytes());
                (splice(xml, sec.open_start, sec.open_end, &rep), sec.open_start)
            } else {
                (splice(xml, sec.close_start, sec.close_start, &item), sec.open_start)
            };
            // Update count on the section's open tag.
            let open_end = out[close..].iter().position(|&c| c == b'>').map(|p| close + p + 1).unwrap_or(close);
            let open = out[close..open_end].to_vec();
            let mut tz = Tokenizer::new(&open);
            if let Some(t) = tz.next_tok()? {
                if t.attr(&open, b"count").is_some() {
                    let new_open = set_attrs(&open, &[("count", (n + 1).to_string())])?;
                    // set_attrs closes Start tags with '>' followed by the rest (nothing here).
                    out = splice(&out, close, open_end, &new_open);
                }
            }
            Ok((out, n))
        }
        None if name == b"numFmts" => {
            // Create it as the first child of <styleSheet>.
            let mut tz = Tokenizer::new(xml);
            while let Some(t) = tz.next_tok()? {
                if t.kind == TokKind::Start && t.local(xml) == b"styleSheet" {
                    let p = String::from_utf8_lossy(prefix_of(t.qname(xml))).into_owned();
                    let mut el = format!("<{p}numFmts count=\"1\">").into_bytes();
                    el.extend(make(&p));
                    el.extend(format!("</{p}numFmts>").into_bytes());
                    return Ok((splice(xml, t.end, t.end, &el), 0));
                }
            }
            Err(Error::Xml("no <styleSheet>".into()))
        }
        None => Err(Error::Refused(format!("styles.xml has no <{}>", String::from_utf8_lossy(name)))),
    }
}

/// Namespace prefix (with colon) of the root element.
fn root_prefix(xml: &[u8]) -> Vec<u8> {
    let mut tz = Tokenizer::new(xml);
    while let Ok(Some(t)) = tz.next_tok() {
        if t.kind == TokKind::Start {
            return prefix_of(t.qname(xml)).to_vec();
        }
    }
    vec![]
}

/// First child element `name` of `el` (bytes), if any.
fn child_el(el: &[u8], name: &[u8]) -> Option<Vec<u8>> {
    let mut tz = Tokenizer::new(el);
    tz.next_tok().ok()??;
    while let Ok(Some(t)) = tz.next_tok() {
        match t.kind {
            TokKind::Start => {
                let s0 = t.start;
                tz.skip_to_end().ok()?;
                if t.local(el) == name {
                    return Some(el[s0..tz.position()].to_vec());
                }
            }
            TokKind::Empty if t.local(el) == name => return Some(el[t.start..t.end].to_vec()),
            _ => {}
        }
    }
    None
}

/// An `<xf>` with its `<alignment>` child updated (created first if absent) and `applyAlignment="1"`.
fn set_alignment(xf: &[u8], prefix: &str, ch: &StyleChange) -> Result<Vec<u8>> {
    let mut tz = Tokenizer::new(xf);
    let open = tz.next_tok()?.ok_or_else(|| Error::Xml("empty xf".into()))?;
    let q = String::from_utf8_lossy(open.qname(xf)).into_owned();
    let mut kids: Vec<(Vec<u8>, Vec<u8>)> = vec![];
    if open.kind == TokKind::Start {
        while let Some(t) = tz.next_tok()? {
            match t.kind {
                TokKind::Start => {
                    tz.skip_to_end()?;
                    kids.push((t.local(xf).to_vec(), xf[t.start..tz.position()].to_vec()));
                }
                TokKind::Empty => kids.push((t.local(xf).to_vec(), xf[t.start..t.end].to_vec())),
                TokKind::End => break,
                _ => {}
            }
        }
    }
    let cur = kids.iter().find(|(l, _)| l == b"alignment").map(|(_, b)| b.clone());
    let mut attrs: Vec<(String, String)> = match &cur {
        Some(a) => {
            let mut t2 = Tokenizer::new(a);
            match t2.next_tok()? {
                Some(t) => t
                    .attrs(a)
                    .map(|(k, v)| (String::from_utf8_lossy(k).into_owned(), String::from_utf8_lossy(v).into_owned()))
                    .collect(),
                None => vec![],
            }
        }
        None => vec![],
    };
    let mut put = |k: &str, v: Option<String>| match (attrs.iter().position(|(x, _)| x == k), v) {
        (Some(i), Some(v)) => attrs[i].1 = v,
        (Some(i), None) => {
            attrs.remove(i);
        }
        (None, Some(v)) => attrs.push((k.into(), v)),
        _ => {}
    };
    if let Some(h) = &ch.h_align {
        put("horizontal", (h != "general").then(|| escape(h).into_owned()));
    }
    if let Some(v) = &ch.v_align {
        put("vertical", (v != "bottom").then(|| escape(v).into_owned()));
    }
    if let Some(w) = ch.wrap {
        put("wrapText", w.then(|| "1".into()));
    }
    let mut al = format!("<{prefix}alignment");
    for (k, v) in &attrs {
        al.push_str(&format!(" {k}=\"{v}\""));
    }
    al.push_str("/>");
    kids.retain(|(l, _)| l != b"alignment");
    if !attrs.is_empty() {
        kids.insert(0, (b"alignment".to_vec(), al.into_bytes()));
    }
    let open_tag = set_attrs(&xf[open.start..open.end], &[("applyAlignment", "1".into())])?;
    // set_attrs on an empty tag returns `<xf .../>`; reopen it.
    let mut out = if open.kind == TokKind::Empty {
        let mut o = open_tag[..open_tag.len() - 2].to_vec();
        o.push(b'>');
        o
    } else {
        open_tag
    };
    for (_, k) in kids {
        out.extend(k);
    }
    out.extend(format!("</{q}>").into_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colors_and_tint() {
        assert_eq!(parse_color("#ffff00").as_deref(), Some("FFFFFF00"));
        assert_eq!(parse_color("red").as_deref(), Some("FFFF0000"));
        assert_eq!(parse_color("nope"), None);
        assert_eq!(apply_tint(0x4472C4, 0.0), 0x4472C4);
        assert_eq!(apply_tint(0x000000, 0.5), 0x808080);
    }
    #[test]
    fn derive_font_sets_bold_and_color_in_order() {
        let f = br#"<font><sz val="11"/><color theme="1"/><name val="Calibri"/></font>"#;
        let ch = StyleChange { bold: Some(true), font_color: Some("FFFF0000".into()), ..Default::default() };
        let out = String::from_utf8(derive_font(f, &ch, "").unwrap()).unwrap();
        assert_eq!(out, r#"<font><b/><sz val="11"/><color rgb="FFFF0000"/><name val="Calibri"/></font>"#);
    }

    #[test]
    fn alignment_border_and_font_size() {
        let mut wb = crate::Workbook::new(&["S"]).unwrap();
        let ch = StyleChange {
            font_size: Some(14.0),
            font_name: Some("Arial".into()),
            h_align: Some("center".into()),
            wrap: Some(true),
            border: Some(Some(("thin".into(), None))),
            ..Default::default()
        };
        let id = wb.derive_style(0, &ch).unwrap();
        assert_eq!(id, 1);
        let x = String::from_utf8(wb.read_part("xl/styles.xml").unwrap().unwrap()).unwrap();
        assert!(x.contains(r#"<font><sz val="14"/><color rgb="FF000000"/><name val="Arial"/></font>"#), "{x}");
        assert!(x.contains(r#"<alignment horizontal="center" wrapText="1"/></xf>"#), "{x}");
        assert!(x.contains(r#"<left style="thin"><color auto="1"/></left>"#), "{x}");
        let st = wb.styles().unwrap();
        let d = st.describe_xf(id).join(", ");
        assert!(d.contains("center") || d.contains("border"), "{d}");
        // Same change again reuses the record.
        assert_eq!(wb.derive_style(0, &ch).unwrap(), 1);
    }
}
