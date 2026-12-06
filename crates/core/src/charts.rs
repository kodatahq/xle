//! Adding charts (column, bar, line, pie, scatter) that plot sheet ranges.
//! New parts: the chart, and a drawing when the sheet has none. Existing
//! parts change only where the chart is registered: the sheet's `<drawing>`
//! element and rels (new drawing), or one appended anchor in the existing
//! drawing and its rels, plus `[Content_Types].xml`.

use crate::cellref::{CellRef, Range};
use crate::error::{Error, Result};
use crate::layout::{root_children, set_child};
use crate::rels::{parse_rels, rels_path_for, resolve_target};
use crate::sheets::{add_relationship, ensure_content_type};
use crate::structure::splice;
use crate::workbook::{SheetKind, Workbook};
use crate::xml::{escape, escape_text, TokKind, Tokenizer};

const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const CT_CHART: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
const CT_DRAWING: &str = "application/vnd.openxmlformats-officedocument.drawing+xml";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartKind {
    Column,
    Bar,
    Line,
    Pie,
    Scatter,
}

/// One data series: sheet-qualified references (`'My sheet'!$B$2:$B$13`) and cached values.
#[derive(Debug, Clone, Default)]
pub struct Series {
    /// Reference to the series name cell, or None.
    pub name_ref: Option<String>,
    pub name: Option<String>,
    pub values_ref: String,
    pub values: Vec<Option<f64>>,
}

#[derive(Debug, Clone)]
pub struct ChartSpec {
    pub kind: ChartKind,
    pub title: Option<String>,
    /// Categories (x values for scatter) reference and cached labels.
    pub categories_ref: Option<String>,
    pub categories: Vec<String>,
    /// For scatter: numeric x values.
    pub x_values: Vec<Option<f64>>,
    pub series: Vec<Series>,
    /// Top-left cell and bottom-right cell of the chart's frame.
    pub from: CellRef,
    pub to: CellRef,
    pub legend: bool,
}

/// Office's default accent colours, used in order for series (or pie slices).
const PALETTE: &[&str] =
    &["4472C4", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47", "264478", "9E480E", "636363", "997300"];

fn fill(c: &str) -> String {
    format!("<a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill>")
}

fn str_cache(vals: &[String]) -> String {
    let mut s = format!("<c:strCache><c:ptCount val=\"{}\"/>", vals.len());
    for (i, v) in vals.iter().enumerate() {
        s.push_str(&format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", escape_text(v)));
    }
    s.push_str("</c:strCache>");
    s
}

fn num_cache(vals: &[Option<f64>]) -> String {
    let mut s = format!("<c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{}\"/>", vals.len());
    for (i, v) in vals.iter().enumerate() {
        if let Some(v) = v {
            s.push_str(&format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", crate::sheet::fmt_number(*v)));
        }
    }
    s.push_str("</c:numCache>");
    s
}

/// The chart part's XML.
pub fn chart_xml(spec: &ChartSpec) -> String {
    let mut sers = String::new();
    for (i, s) in spec.series.iter().enumerate() {
        let mut x = format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>");
        match (&s.name_ref, &s.name) {
            (Some(r), n) => x.push_str(&format!(
                "<c:tx><c:strRef><c:f>{}</c:f>{}</c:strRef></c:tx>",
                escape_text(r),
                str_cache(&[n.clone().unwrap_or_default()])
            )),
            (None, Some(n)) => x.push_str(&format!("<c:tx><c:v>{}</c:v></c:tx>", escape_text(n))),
            (None, None) => {}
        }
        let col = PALETTE[i % PALETTE.len()];
        match spec.kind {
            ChartKind::Line => x.push_str(&format!(
                "<c:spPr><a:ln w=\"28575\" cap=\"rnd\">{}<a:round/></a:ln></c:spPr><c:marker><c:symbol val=\"none\"/></c:marker>",
                fill(col)
            )),
            ChartKind::Scatter => x.push_str(&format!(
                "<c:spPr><a:ln w=\"19050\"><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"circle\"/><c:size val=\"6\"/><c:spPr>{}</c:spPr></c:marker>",
                fill(col)
            )),
            ChartKind::Column | ChartKind::Bar => {
                x.push_str(&format!("<c:spPr>{}</c:spPr><c:invertIfNegative val=\"0\"/>", fill(col)))
            }
            ChartKind::Pie => {
                let n = spec.categories.len().max(s.values.len());
                for k in 0..n {
                    x.push_str(&format!(
                        "<c:dPt><c:idx val=\"{k}\"/><c:bubble3D val=\"0\"/><c:spPr>{}<a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:ln></c:spPr></c:dPt>",
                        fill(PALETTE[k % PALETTE.len()])
                    ));
                }
            }
        }
        if spec.kind == ChartKind::Scatter {
            if let Some(c) = &spec.categories_ref {
                x.push_str(&format!(
                    "<c:xVal><c:numRef><c:f>{}</c:f>{}</c:numRef></c:xVal>",
                    escape_text(c),
                    num_cache(&spec.x_values)
                ));
            }
            x.push_str(&format!(
                "<c:yVal><c:numRef><c:f>{}</c:f>{}</c:numRef></c:yVal>",
                escape_text(&s.values_ref),
                num_cache(&s.values)
            ));
            x.push_str("<c:smooth val=\"0\"/>");
        } else {
            if let Some(c) = &spec.categories_ref {
                x.push_str(&format!(
                    "<c:cat><c:strRef><c:f>{}</c:f>{}</c:strRef></c:cat>",
                    escape_text(c),
                    str_cache(&spec.categories)
                ));
            }
            x.push_str(&format!(
                "<c:val><c:numRef><c:f>{}</c:f>{}</c:numRef></c:val>",
                escape_text(&s.values_ref),
                num_cache(&s.values)
            ));
            if spec.kind == ChartKind::Line {
                x.push_str("<c:smooth val=\"0\"/>");
            }
        }
        x.push_str("</c:ser>");
        sers.push_str(&x);
    }
    let ax = "<c:axId val=\"500000001\"/><c:axId val=\"500000002\"/>";
    let cat_ax = |pos: &str| {
        format!("<c:catAx><c:axId val=\"500000001\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{pos}\"/><c:numFmt formatCode=\"General\" sourceLinked=\"1\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"500000002\"/><c:crosses val=\"autoZero\"/><c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx>")
    };
    let val_ax = |id: &str, cross: &str, pos: &str, grid: bool| {
        format!("<c:valAx><c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{pos}\"/>{}<c:numFmt formatCode=\"General\" sourceLinked=\"1\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"{cross}\"/><c:crosses val=\"autoZero\"/><c:crossBetween val=\"between\"/></c:valAx>", if grid { "<c:majorGridlines/>" } else { "" })
    };
    let plot = match spec.kind {
        ChartKind::Column | ChartKind::Bar => format!(
            "<c:barChart><c:barDir val=\"{}\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>{sers}<c:gapWidth val=\"150\"/>{ax}</c:barChart>{}{}",
            if spec.kind == ChartKind::Bar { "bar" } else { "col" },
            cat_ax(if spec.kind == ChartKind::Bar { "l" } else { "b" }),
            val_ax("500000002", "500000001", if spec.kind == ChartKind::Bar { "b" } else { "l" }, true)
        ),
        ChartKind::Line => format!(
            "<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{sers}<c:marker val=\"1\"/>{ax}</c:lineChart>{}{}",
            cat_ax("b"),
            val_ax("500000002", "500000001", "l", true)
        ),
        ChartKind::Pie => format!("<c:pieChart><c:varyColors val=\"1\"/>{sers}<c:firstSliceAng val=\"0\"/></c:pieChart>"),
        ChartKind::Scatter => format!(
            "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:varyColors val=\"0\"/>{}{ax}</c:scatterChart>{}{}",
            sers,
            val_ax("500000001", "500000002", "b", false),
            val_ax("500000002", "500000001", "l", true)
        ),
    };
    let title = match &spec.title {
        Some(t) => format!(
            "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>",
            escape_text(t)
        ),
        None => "<c:autoTitleDeleted val=\"1\"/>".into(),
    };
    let legend = if spec.legend {
        format!(
            "<c:legend><c:legendPos val=\"{}\"/><c:overlay val=\"0\"/></c:legend>",
            if spec.kind == ChartKind::Pie { "r" } else { "b" }
        )
    } else {
        String::new()
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<c:chartSpace xmlns:c=\"{NS_C}\" xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\"><c:roundedCorners val=\"0\"/><c:chart>{title}<c:plotArea><c:layout/>{plot}</c:plotArea>{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart></c:chartSpace>"
    )
}

fn anchor_xml(p: &str, spec: &ChartSpec, id: u32, rid: &str) -> String {
    let (f, t) = (spec.from, spec.to);
    let name = spec.title.clone().unwrap_or_else(|| format!("Chart {id}"));
    format!(
        "<{p}twoCellAnchor editAs=\"oneCell\"><{p}from><{p}col>{}</{p}col><{p}colOff>0</{p}colOff><{p}row>{}</{p}row><{p}rowOff>0</{p}rowOff></{p}from><{p}to><{p}col>{}</{p}col><{p}colOff>0</{p}colOff><{p}row>{}</{p}row><{p}rowOff>0</{p}rowOff></{p}to><{p}graphicFrame macro=\"\"><{p}nvGraphicFramePr><{p}cNvPr id=\"{id}\" name=\"{}\"/><{p}cNvGraphicFramePr/></{p}nvGraphicFramePr><{p}xfrm><a:off xmlns:a=\"{NS_A}\" x=\"0\" y=\"0\"/><a:ext xmlns:a=\"{NS_A}\" cx=\"0\" cy=\"0\"/></{p}xfrm><a:graphic xmlns:a=\"{NS_A}\"><a:graphicData uri=\"{NS_C}\"><c:chart xmlns:c=\"{NS_C}\" xmlns:r=\"{NS_R}\" r:id=\"{rid}\"/></a:graphicData></a:graphic></{p}graphicFrame><{p}clientData/></{p}twoCellAnchor>",
        f.col - 1,
        f.row - 1,
        t.col - 1,
        t.row - 1,
        escape(&name)
    )
}

impl Workbook {
    pub(crate) fn free_part(&self, dir: &str, stem: &str, ext: &str) -> String {
        let names: std::collections::HashSet<String> =
            self.pkg.part_names().iter().map(|n| n.to_ascii_lowercase()).collect();
        (1..).map(|n| format!("{dir}/{stem}{n}.{ext}")).find(|p| !names.contains(&p.to_ascii_lowercase())).unwrap()
    }

    /// Add a chart to `sheet`. Returns the chart part name.
    pub fn add_chart(&mut self, sheet: &str, spec: &ChartSpec) -> Result<String> {
        if spec.series.is_empty() {
            return Err(Error::Refused("a chart needs at least one data series".into()));
        }
        if spec.from.row > spec.to.row || spec.from.col > spec.to.col {
            return Err(Error::InvalidRef("chart frame: the end cell must be below and right of the start".into()));
        }
        self.flush()?;
        let si = self.sheet_idx(sheet)?;
        if self.sheets[si].kind != SheetKind::Worksheet {
            return Err(Error::NotAWorksheet(sheet.to_string()));
        }
        let part = self.sheets[si].part.clone().ok_or_else(|| Error::Package(format!("sheet {sheet} has no part")))?;
        let chart_part = self.free_part("xl/charts", "chart", "xml");
        let rels_path = rels_path_for(&part);
        let sheet_rels = self.pkg.read(&rels_path)?;
        let existing = match &sheet_rels {
            Some(x) => parse_rels(x)?
                .into_iter()
                .find(|r| !r.external && r.rel_type.ends_with("/drawing"))
                .map(|r| resolve_target(&part, &r.target)),
            None => None,
        };
        let mut ct = self.pkg.read("[Content_Types].xml")?.unwrap_or_default();
        if let Some(n) = ensure_content_type(&ct, &chart_part, CT_CHART)? {
            ct = n;
        }
        match existing {
            Some(drawing) => {
                let dx = self.pkg.read(&drawing)?.ok_or_else(|| {
                    Error::Refused(format!(
                        "sheet {sheet:?} refers to a drawing ({drawing}) that is missing from the file; open and save it in Excel to repair it, then add the chart"
                    ))
                })?;
                let drels = rels_path_for(&drawing);
                let target = crate::sheets::relative_path(&drawing, &chart_part);
                let (nr, rid) = add_relationship(self.pkg.read(&drels)?, &format!("{NS_R}/chart"), &target, false)?;
                // Next shape id, and the root's prefix.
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
                let el = anchor_xml(&p, spec, max_id + 1, &rid);
                self.pkg.write(&drawing, splice(&dx, close, close, el.as_bytes()));
                self.pkg.write(&drels, nr);
            }
            None => {
                let drawing = self.free_part("xl/drawings", "drawing", "xml");
                let dxml = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<xdr:wsDr xmlns:xdr=\"{NS_XDR}\" xmlns:a=\"{NS_A}\">{}</xdr:wsDr>",
                    anchor_xml("xdr:", spec, 2, "rId1")
                );
                let drels = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{NS_R}/chart\" Target=\"{}\"/></Relationships>",
                    escape(&crate::sheets::relative_path(&drawing, &chart_part))
                );
                self.pkg.write(&drawing, dxml.into_bytes());
                self.pkg.write(&rels_path_for(&drawing), drels.into_bytes());
                if let Some(n) = ensure_content_type(&ct, &drawing, CT_DRAWING)? {
                    ct = n;
                }
                let target = crate::sheets::relative_path(&part, &drawing);
                let (nr, rid) = add_relationship(sheet_rels, &format!("{NS_R}/drawing"), &target, false)?;
                self.pkg.write(&rels_path, nr);
                let sx = self.pkg.read(&part)?.ok_or_else(|| Error::Package(format!("missing {part}")))?;
                let (p, _, _) = root_children(&sx)?;
                // The r: prefix must be declared on the worksheet.
                let (sx, rp) = ensure_r_namespace(&sx)?;
                let el = format!("<{p}drawing {rp}:id=\"{rid}\"/>");
                let nx = set_child(&sx, b"drawing", Some(el.as_bytes()))?.unwrap_or(sx);
                self.pkg.write(&part, nx);
                self.loaded.remove(&si);
            }
        }
        self.pkg.write("[Content_Types].xml", ct);
        self.pkg.write(&chart_part, chart_xml(spec).into_bytes());
        Ok(chart_part)
    }
}

/// The prefix bound to the relationships namespace on the root element,
/// declaring `xmlns:r` if there is none.
pub(crate) fn ensure_r_namespace(xml: &[u8]) -> Result<(Vec<u8>, String)> {
    let mut tz = Tokenizer::new(xml);
    while let Some(t) = tz.next_tok()? {
        if t.kind == TokKind::Start {
            for (k, v) in t.attrs(xml) {
                if let Some(pfx) = k.strip_prefix(b"xmlns:") {
                    if v == NS_R.as_bytes() {
                        return Ok((xml.to_vec(), String::from_utf8_lossy(pfx).into_owned()));
                    }
                }
            }
            let decl = if t.attr(xml, b"xmlns:r").is_some() { "xlerel" } else { "r" };
            let ins = format!(" xmlns:{decl}=\"{NS_R}\"");
            return Ok((splice(xml, t.attrs.1, t.attrs.1, ins.as_bytes()), decl.to_string()));
        }
    }
    Err(Error::Xml("no root element".into()))
}

/// Default frame: right of `data`, 8 columns by 15 rows.
pub fn default_frame(data: &Range) -> (CellRef, CellRef) {
    let from = CellRef { row: data.first.row, col: data.last.col + 2 };
    (from, CellRef { row: from.row + 15, col: from.col + 8 })
}
