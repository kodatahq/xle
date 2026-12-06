//! Basic formatting for agents: number format, bold, italic, fill, font
//! colour, and "like" another cell (copy its style). New `cellXfs` records are
//! appended to styles.xml; existing records and indices never change.

use crate::util::{err, quote_sheet, E, R};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use xle_core::styles::parse_color;
use xle_core::{CellRef, StyleChange, Workbook};

/// Where a cell's base style comes from.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Like {
    /// The cell's own style.
    #[default]
    Own,
    /// A fixed cell (`Sheet!A1` or `A1` on the target's sheet).
    Cell(String),
    /// The cell directly above / to the left of each target cell.
    Above,
    Left,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct StyleSpec {
    pub like: Like,
    pub change: StyleChange,
}

impl StyleSpec {
    pub fn is_empty(&self) -> bool {
        self.like == Like::Own && self.change.is_empty()
    }

    /// `{like?, number_format?, bold?, italic?, fill?, color?}` (aliases: format, font_color).
    pub fn from_json(v: &Value) -> R<StyleSpec> {
        let o = v
            .as_object()
            .ok_or_else(|| E("style must be an object like {\"bold\": true, \"fill\": \"yellow\"}".into()))?;
        let mut s = StyleSpec::default();
        let mut border_color = None;
        for (k, x) in o {
            match k.as_str() {
                "like" | "copy_from" => {
                    s.like = parse_like(x.as_str().ok_or_else(|| E("style.like must be a string".into()))?)
                }
                "number_format" | "format" | "num_fmt" => {
                    s.change.num_fmt =
                        Some(number_format(x.as_str().ok_or_else(|| E("number_format must be a string".into()))?))
                }
                "size" | "font_size" => {
                    let n = x.as_f64().ok_or_else(|| E("font_size must be a number (points)".into()))?;
                    s.change.font_size = Some(font_size(n)?);
                }
                "font" | "font_name" => {
                    s.change.font_name =
                        Some(x.as_str().ok_or_else(|| E("font must be a name like Arial".into()))?.to_string())
                }
                "underline" => {
                    s.change.underline = Some(x.as_bool().ok_or_else(|| E("underline must be true/false".into()))?)
                }
                "align" | "horizontal" | "h_align" => {
                    s.change.h_align = Some(h_align(x.as_str().ok_or_else(|| E("align must be a string".into()))?)?)
                }
                "valign" | "vertical" | "v_align" => {
                    s.change.v_align = Some(v_align(x.as_str().ok_or_else(|| E("valign must be a string".into()))?)?)
                }
                "wrap" | "wrap_text" => {
                    s.change.wrap = Some(x.as_bool().ok_or_else(|| E("wrap must be true/false".into()))?)
                }
                "border" => {
                    s.change.border = match x {
                        Value::Null => Some(None),
                        Value::String(b) => border(b)?,
                        Value::Bool(false) => Some(None),
                        Value::Bool(true) => Some(Some(("thin".into(), None))),
                        _ => return err("border must be a line style (thin, medium, thick, dashed, dotted, double, hair) or \"none\""),
                    }
                }
                "border_color" => {
                    let c = color(x.as_str().ok_or_else(|| E("border_color must be a string".into()))?)?;
                    border_color = Some(c);
                }
                "border_sides" | "sides" => {
                    s.change.border_sides = sides(x)?;
                }
                "bold" => s.change.bold = Some(x.as_bool().ok_or_else(|| E("bold must be true/false".into()))?),
                "italic" => s.change.italic = Some(x.as_bool().ok_or_else(|| E("italic must be true/false".into()))?),
                "fill" => {
                    s.change.fill = Some(match x {
                        Value::Null => None,
                        Value::String(c) if c.eq_ignore_ascii_case("none") => None,
                        Value::String(c) => Some(color(c)?),
                        _ => return err("fill must be a colour (\"FFFF00\", \"#FFFF00\", \"yellow\") or \"none\""),
                    })
                }
                "color" | "font_color" => {
                    s.change.font_color = Some(color(x.as_str().ok_or_else(|| E("color must be a string".into()))?)?)
                }
                other => {
                    return err(format!(
                        "unknown style key {other:?}; use like, number_format, bold, italic, underline, fill, color, font, size, align, valign, wrap, border, border_color, border_sides"
                    ))
                }
            }
        }
        if let Some(c) = border_color {
            match &mut s.change.border {
                Some(Some((_, col))) => *col = Some(c),
                None => s.change.border = Some(Some(("thin".into(), Some(c)))),
                Some(None) => {}
            }
        }
        if !s.change.border_sides.is_empty() && s.change.border.is_none() {
            s.change.border = Some(Some(("thin".into(), None)));
        }
        Ok(s)
    }
}

/// Number format code, with short names for the common ones.
pub fn number_format(code: &str) -> String {
    match code.trim().to_ascii_lowercase().as_str() {
        "integer" | "int" | "thousands" => "#,##0".into(),
        "number" | "decimal" | "decimal2" => "#,##0.00".into(),
        "percent" | "pct" => "0%".into(),
        "percent1" => "0.0%".into(),
        "percent2" => "0.00%".into(),
        "currency" | "usd" | "dollar" => "\"$\"#,##0.00".into(),
        "eur" | "euro" => "#,##0.00\\ \"€\"".into(),
        "gbp" => "\"£\"#,##0.00".into(),
        "accounting" => "_(\"$\"* #,##0.00_);_(\"$\"* \\(#,##0.00\\);_(\"$\"* \"-\"??_);_(@_)".into(),
        "date" => "yyyy-mm-dd".into(),
        "datetime" => "yyyy-mm-dd hh:mm".into(),
        "time" => "hh:mm:ss".into(),
        "text" => "@".into(),
        "general" => "General".into(),
        _ => code.to_string(),
    }
}

pub fn font_size(n: f64) -> R<f64> {
    if !(1.0..=409.0).contains(&n) {
        return err(format!("font size {n} is out of range (1 to 409 points)"));
    }
    Ok(n)
}

pub fn h_align(a: &str) -> R<String> {
    let l = a.trim().to_ascii_lowercase();
    Ok(match l.as_str() {
        "general" | "left" | "center" | "right" | "fill" | "justify" | "distributed" => l,
        "centre" | "middle" => "center".into(),
        "center-across" | "centercontinuous" | "center_across" => "centerContinuous".into(),
        _ => return err(format!("align {a:?}: use left, center, right, justify, fill, center-across or general")),
    })
}

pub fn v_align(a: &str) -> R<String> {
    let l = a.trim().to_ascii_lowercase();
    Ok(match l.as_str() {
        "top" | "center" | "bottom" | "justify" | "distributed" => l,
        "middle" | "centre" => "center".into(),
        _ => return err(format!("valign {a:?}: use top, center or bottom")),
    })
}

/// A border line style and colour, or no border.
pub type Border = Option<(String, Option<String>)>;

/// `thin`, `medium`, `thick`, `dashed`, `dotted`, `double`, `hair` or `none`.
pub fn border(b: &str) -> R<Option<Border>> {
    let l = b.trim().to_ascii_lowercase();
    Ok(Some(match l.as_str() {
        "none" | "no" | "off" => None,
        "thin" | "medium" | "thick" | "dashed" | "dotted" | "double" | "hair" => Some((l, None)),
        "mediumdashed" | "medium-dashed" => Some(("mediumDashed".into(), None)),
        _ => return err(format!("border {b:?}: use thin, medium, thick, dashed, dotted, double, hair or none")),
    }))
}

pub fn sides(v: &Value) -> R<Vec<String>> {
    let list: Vec<String> = match v {
        Value::String(s) => s.split(',').map(|x| x.trim().to_ascii_lowercase()).filter(|x| !x.is_empty()).collect(),
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_ascii_lowercase())).collect(),
        _ => return err("border_sides must be a list like [\"top\", \"bottom\"]"),
    };
    for s in &list {
        if !matches!(s.as_str(), "left" | "right" | "top" | "bottom") {
            return err(format!("border side {s:?}: use left, right, top, bottom"));
        }
    }
    Ok(list)
}

pub fn color(c: &str) -> R<String> {
    parse_color(c).ok_or_else(|| {
        E(format!("{c:?} is not a colour; use hex like FFFF00 or #FFFF00, or a name (yellow, red, green, blue, orange, gray, lightgray, lightblue, lightgreen, lightyellow, pink)"))
    })
}

pub fn parse_like(s: &str) -> Like {
    match s.trim().to_ascii_lowercase().as_str() {
        "" | "own" | "self" => Like::Own,
        "above" | "up" => Like::Above,
        "left" => Like::Left,
        _ => Like::Cell(s.trim().to_string()),
    }
}

/// Applies style specs to cells, reusing derived records.
pub struct Styler {
    cache: HashMap<(u32, String), u32>,
    /// sheet -> (cell -> new style index)
    pub applied: BTreeMap<String, BTreeMap<CellRef, u32>>,
}

impl Default for Styler {
    fn default() -> Self {
        Self::new()
    }
}

impl Styler {
    pub fn new() -> Self {
        Styler { cache: HashMap::new(), applied: BTreeMap::new() }
    }

    pub fn apply(&mut self, wb: &mut Workbook, sheet: &str, cells: &[CellRef], spec: &StyleSpec) -> R<()> {
        if spec.is_empty() {
            return Ok(());
        }
        let key = format!("{:?}", spec.change);
        for at in cells {
            let base = match &spec.like {
                Like::Own => wb.effective_style(sheet, &at.to_a1())?,
                Like::Above => {
                    if at.row <= 1 {
                        return err(format!(
                            "{}!{}: there is no cell above row 1 to copy the style from",
                            quote_sheet(sheet),
                            at.to_a1()
                        ));
                    }
                    wb.effective_style(sheet, &CellRef { row: at.row - 1, col: at.col }.to_a1())?
                }
                Like::Left => {
                    if at.col <= 1 {
                        return err(format!(
                            "{}!{}: there is no cell left of column A to copy the style from",
                            quote_sheet(sheet),
                            at.to_a1()
                        ));
                    }
                    wb.effective_style(sheet, &CellRef { row: at.row, col: at.col - 1 }.to_a1())?
                }
                Like::Cell(c) => {
                    let (s, a) = match crate::util::split_sheet(c) {
                        Some((s, a)) => (s, a),
                        None => (sheet.to_string(), c.clone()),
                    };
                    let a = a.replace('$', "");
                    CellRef::parse(&a).map_err(|_| {
                        E(format!("style like {c:?}: expected a cell such as B5, Sheet1!B5, above or left"))
                    })?;
                    let s = wb
                        .sheet_names()
                        .into_iter()
                        .find(|x| x.eq_ignore_ascii_case(&s))
                        .ok_or_else(|| E(format!("style like {c:?}: no sheet named {s:?}")))?;
                    wb.effective_style(&s, &a)?
                }
            }
            .unwrap_or(0);
            let xf = match self.cache.get(&(base, key.clone())) {
                Some(x) => *x,
                None => {
                    let x = wb.derive_style(base, &spec.change)?;
                    self.cache.insert((base, key.clone()), x);
                    x
                }
            };
            wb.set_style(sheet, &at.to_a1(), xf)?;
            self.applied.entry(sheet.to_string()).or_default().insert(*at, xf);
        }
        Ok(())
    }

    pub fn count(&self) -> usize {
        self.applied.values().map(|m| m.len()).sum()
    }

    /// `{ "Sheet!A1:A9": "bold, fill #FFFF00", … }`
    pub fn report(&self, wb: &mut Workbook) -> R<Value> {
        let st = wb.styles()?;
        let mut out = Map::new();
        for (sheet, cells) in &self.applied {
            let by: BTreeMap<CellRef, String> = cells
                .iter()
                .map(|(c, x)| {
                    let d = st.describe_xf(*x).join(", ");
                    (*c, if d.is_empty() { "default style".to_string() } else { d })
                })
                .collect();
            for (look, ranges) in crate::read::group_formats(&by) {
                let rs: Vec<String> =
                    ranges.as_str().unwrap_or("").split(',').map(|r| format!("{}!{r}", quote_sheet(sheet))).collect();
                out.insert(rs.join(","), json!(look));
            }
        }
        Ok(Value::Object(out))
    }
}

/// `xle style`: format cells without changing their values.
pub fn style(
    bytes: &[u8],
    targets: &[String],
    sheet: Option<&str>,
    spec: &StyleSpec,
    recalc_on_open: bool,
) -> R<(Vec<u8>, Value)> {
    if spec.is_empty() {
        return err("nothing to do: give --bold, --italic, --fill, --color, --format, --size, --font, --align, --wrap, --border or --like");
    }
    if targets.is_empty() {
        return err("style needs at least one TARGET (A1:D1, Sheet!B2:B9, a table column…)");
    }
    let mut d = crate::Doc::open(bytes.to_vec())?;
    d.wb.options.recalc_on_open = recalc_on_open;
    let mut st = Styler::new();
    for t in targets {
        let res = crate::read::resolve(&mut d.wb, &d.meta, t, sheet).map_err(|e| E(format!("{t}: {e}")))?;
        let r = res.range;
        let n = (r.last.row - r.first.row + 1) as u64 * (r.last.col - r.first.col + 1) as u64;
        if n > 1_000_000 {
            return err(format!("{t}: {n} cells; format at most 1,000,000 at a time"));
        }
        let cells: Vec<CellRef> = (r.first.row..=r.last.row)
            .flat_map(|row| (r.first.col..=r.last.col).map(move |col| CellRef { row, col }))
            .collect();
        st.apply(&mut d.wb, &res.sheet, &cells, spec)?;
    }
    let out = d.wb.save()?;
    let mut w2 = Workbook::open(out.clone())?;
    let rep = json!({"cells_set": 0, "changes": [], "cells_styled": st.count(), "styles": st.report(&mut w2)?});
    Ok((out, rep))
}
