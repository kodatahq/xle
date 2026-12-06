//! Round 2: formatting (append-only styles), richer reads (features, styles,
//! merged ranges, comments, raw XML) and sheet rename with reference rewriting.
//! Fixture tests always run; corpus tests run when `corpus/.cache` is present.

use serde_json::{json, Value};
use std::io::{Cursor, Read};
use std::path::PathBuf;
use xle_agent::edit::EditSpec;
use xle_agent::read::ReadArgs;
use xle_agent::style::StyleSpec;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(root().join("tests/fixtures").join(name)).unwrap()
}
fn corpus(name: &str) -> Option<Vec<u8>> {
    std::fs::read(root().join("corpus/.cache").join(name)).ok()
}
fn corpus_files() -> Vec<(String, Vec<u8>)> {
    let dir = root().join("corpus/.cache");
    let Ok(rd) = std::fs::read_dir(&dir) else { return vec![] };
    let mut v: Vec<(String, Vec<u8>)> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| (n.ends_with(".xlsx") || n.ends_with(".xlsm")) && !n.contains("worldbank"))
        .map(|n| {
            let b = std::fs::read(dir.join(&n)).unwrap();
            (n, b)
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}
fn part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut f = z.by_name(name).unwrap();
    let mut s = String::new();
    f.read_to_string(&mut s).unwrap();
    s
}
fn edit(cell: &str, value: Value) -> EditSpec {
    EditSpec { target: cell.into(), sheet: None, value, style: None }
}
fn style(v: Value) -> StyleSpec {
    StyleSpec::from_json(&v).unwrap()
}
fn styles_of(bytes: &[u8], target: &str) -> Value {
    let v =
        xle_agent::read(bytes, &ReadArgs { target: Some(target.into()), styles: true, ..Default::default() }).unwrap();
    v["styles"].clone()
}

// ---------------------------------------------------------------- styles

#[test]
fn style_appends_records_and_keeps_existing_indices() {
    let b = fixture("WithChartSheet.xlsx");
    let before = xle_core::Workbook::open(b.clone()).unwrap().styles().unwrap();
    let (out, rep) = xle_agent::style::style(
        &b,
        &["Sheet1!A1:D1".into()],
        None,
        &style(json!({"bold": true, "fill": "yellow", "color": "#C00000"})),
        true,
    )
    .unwrap();
    assert_eq!(rep["cells_styled"], 4);
    let after = xle_core::Workbook::open(out.clone()).unwrap().styles().unwrap();
    assert!(after.xfs.len() > before.xfs.len());
    // Every existing record still describes the same look.
    for i in 0..before.xfs.len() as u32 {
        assert_eq!(before.describe_xf(i), after.describe_xf(i), "xf {i}");
    }
    assert_eq!(styles_of(&out, "Sheet1!A1:D1"), json!({"bold, color #C00000, fill #FFFF00": "A1:D1"}));
    // The diff calls the appended records expected, and the edit lossless.
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert!(d.to_string().contains("style records appended"), "{d}");
    // Same look again: no new records.
    let (out2, _) = xle_agent::style::style(
        &out,
        &["Sheet1!A1:D1".into()],
        None,
        &style(json!({"bold": true, "fill": "yellow", "color": "#C00000"})),
        true,
    )
    .unwrap();
    assert_eq!(part(&out, "xl/styles.xml"), part(&out2, "xl/styles.xml"));
}

#[test]
fn set_with_like_above_and_number_format() {
    let b = fixture("WithChartSheet.xlsx");
    let base = xle_core::Workbook::open(b.clone()).unwrap().get_cell("Sheet1", "C13").unwrap().style;
    let mut e = edit("Sheet1!C14", json!("=SUM(C2:C13)"));
    e.style = Some(style(json!({"like": "above", "bold": true, "number_format": "#,##0"})));
    let (out, rep) = xle_agent::apply(&b, &[e], true).unwrap();
    assert_eq!(rep["cells_styled"], 1, "{rep}");
    let st = styles_of(&out, "Sheet1!C14");
    assert!(st.to_string().contains("format #,##0, bold"), "{st}");
    let mut w = xle_core::Workbook::open(out.clone()).unwrap();
    let c = w.get_cell("Sheet1", "C14").unwrap();
    assert_eq!(c.formula.as_deref(), Some("SUM(C2:C13)"));
    assert_ne!(c.style, base);
    // JSON edits carry the style too; a bad colour is rejected before anything is written.
    let bad = xle_agent::edit::parse_edits(&json!([{"cell": "A1", "value": 1, "style": {"fill": "nope"}}]), None);
    assert!(bad.unwrap_err().0.contains("not a colour"));
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
}

#[test]
fn inserted_rows_take_the_format_of_the_row_above_and_fill_down_copies_formats() {
    let b = fixture("WithChartSheet.xlsx");
    // Give row 3 a look, then insert a row before row 4.
    let (b, _) =
        xle_agent::style::style(&b, &["Sheet1!A3:D3".into()], None, &style(json!({"fill": "lightblue"})), true)
            .unwrap();
    let (out, rep) = xle_agent::shift(&b, "Sheet1!4", None, None, true, Some(true), &[], true).unwrap();
    assert!(rep["notes"].to_string().contains("formatted like row 3"), "{rep}");
    assert_eq!(rep["lossless"], true, "{rep}");
    assert!(styles_of(&out, "Sheet1!A4:D4").to_string().contains("fill #DDEBF7"));
    let (out_none, _) =
        xle_agent::shift_with(&b, "Sheet1!4", None, None, true, Some(true), &[], true, Some("none")).unwrap();
    assert!(!styles_of(&out_none, "Sheet1!A4:D4").to_string().contains("fill"));
    // fill-down: unformatted targets take the source format.
    let (b2, _) =
        xle_agent::style::style(&b, &["Sheet1!G2".into()], None, &style(json!({"number_format": "0.0%"})), true)
            .unwrap();
    let (b2, _) = xle_agent::apply(&b2, &[edit("Sheet1!G2", json!("=C2/D2"))], true).unwrap();
    let (out, rep) = xle_agent::fill(&b2, "Sheet1!G2:G13", None, None, false, true, true).unwrap();
    assert_eq!(rep["cells_styled"], 11, "{rep}");
    assert_eq!(styles_of(&out, "Sheet1!G2:G13"), json!({"format 0.0%": "G2:G13"}));
}

#[test]
fn rows_inserted_under_a_table_header_take_the_data_row_format() {
    let b = fixture("ExcelPivotTableSample.xlsx");
    // Table Tabelle1 has its header on row 1: make the header bold and row 2 green.
    let (b, _) =
        xle_agent::style::style(&b, &["Tabelle1!E1:G1".into()], None, &style(json!({"bold": true})), true).unwrap();
    let (b, _) =
        xle_agent::style::style(&b, &["Tabelle1!E2:G2".into()], None, &style(json!({"fill": "lightgreen"})), true)
            .unwrap();
    let (out, rep) = xle_agent::shift(&b, "Tabelle1!2", None, None, true, Some(true), &[], true).unwrap();
    assert!(rep["notes"].to_string().contains("formatted like row 3"), "{rep}");
    let st = styles_of(&out, "Tabelle1!E2:G2").to_string();
    assert!(st.contains("fill #E2EFDA") && !st.contains("bold"), "{st}");
}

#[test]
fn corpus_style_is_lossless_and_append_only_on_every_file() {
    for (n, b) in corpus_files() {
        let w = xle_core::Workbook::open(b.clone()).unwrap().sheet_names();
        let mut wb = xle_core::Workbook::open(b.clone()).unwrap();
        let sheet = wb.sheets().iter().find(|s| s.kind == xle_core::SheetKind::Worksheet).unwrap().name.clone();
        let _ = w;
        let before = wb.styles().unwrap();
        let q = xle_core::sheets::quote_sheet_name(&sheet);
        let (out, _) = xle_agent::style::style(
            &b,
            &[format!("{q}!A1:C3")],
            None,
            &style(json!({"bold": true, "fill": "yellow", "number_format": "0.00%"})),
            true,
        )
        .unwrap_or_else(|e| panic!("{n}: {e}"));
        let after = xle_core::Workbook::open(out.clone()).unwrap().styles().unwrap();
        for i in 0..before.xfs.len() as u32 {
            assert_eq!(before.describe_xf(i), after.describe_xf(i), "{n}: xf {i}");
        }
        let d = xle_agent::diff(&b, &out, 0).unwrap();
        assert_eq!(d["lossless"], true, "{n}: {}", d["verdict"]);
    }
}

// ---------------------------------------------------------------- reads

#[test]
fn features_lists_pivots_comments_merges_and_chart_series() {
    let v = xle_agent::features::features(&fixture("WithChartSheet.xlsx"), None, &[]).unwrap();
    let t = xle_agent::features::features_text(&v);
    assert!(t.contains("pivot name: PivotTable1; at: A3:G9; source: Sheet1!A1:D13"), "{t}");
    let v = xle_agent::features::features(&fixture("57181.xlsm"), None, &["charts".into(), "comments".into()]).unwrap();
    let t = xle_agent::features::features_text(&v);
    assert!(t.contains("comment AF6 [ALCATEL]: Zahl der"), "{t}");
    assert!(t.contains("categories: CCSInfo!$W$1:$W$30; values: Detailed_report!$I$8:$I$37"), "{t}");
    assert!(!t.contains("names:"), "only charts and comments were asked for");
    let e = xle_agent::features::features(&fixture("57181.xlsm"), None, &["nope".into()]).unwrap_err();
    assert!(e.0.contains("kinds:"));
}

#[test]
fn corpus_features_cf_validation_and_reads() {
    if let Some(b) = corpus("poi_cf_x14.xlsx") {
        let t = xle_agent::features::features_text(&xle_agent::features::features(&b, None, &[]).unwrap());
        assert!(t.contains("cond format C2:C17; type: cellIs; operator: greaterThan; formulas: =0; look: color #006100, fill #C6EFCE"), "{t}");
        assert!(t.contains("iconSet 3TrafficLights2"), "{t}");
    }
    if let Some(b) = corpus("poi_dv_x14.xlsx") {
        let t =
            xle_agent::features::features_text(&xle_agent::features::features(&b, Some("samplelist"), &[]).unwrap());
        assert!(t.contains("validation E22:E223; type: list; formula1: lists!$A$2:$A$22"), "{t}");
        assert!(t.contains("protected=true"), "{t}");
    }
    if let Some(b) = corpus("gov_us_census_state_pop.xlsx") {
        let v = xle_agent::read(&b, &ReadArgs { target: Some("A1:F6".into()), styles: true, ..Default::default() })
            .unwrap();
        assert_eq!(v["merged"], json!(["A1:F1", "A2:F2", "A3:A4", "B3:B4", "C3:F3"]));
        assert!(v["styles"].to_string().contains("format #,##0"), "{}", v["styles"]);
        let md = xle_agent::read::read_markdown(&v);
        assert!(md.contains("merged: A1:F1"), "{md}");
    }
    if let Some(b) = corpus("poi_45544_chart_comments.xlsx") {
        let v =
            xle_agent::read(&b, &ReadArgs { target: Some("'Profile of Class'!A1:C3".into()), ..Default::default() })
                .unwrap();
        assert_eq!(v["comments"]["A2"], "XPVMWARE01: testdoc");
    }
}

#[test]
fn raw_xml_lists_parts_pages_and_shows_cells() {
    let b = fixture("WithChartSheet.xlsx");
    let v = xle_agent::features::raw_xml(&b, None, None, 0, 100).unwrap();
    assert!(v["parts"].to_string().contains("xl/workbook.xml"));
    let v = xle_agent::features::raw_xml(&b, Some("xl/workbook.xml"), None, 0, 50).unwrap();
    assert_eq!(v["text"].as_str().unwrap().chars().count(), 50);
    assert_eq!(v["next_offset"], 50);
    let v = xle_agent::features::raw_xml(&b, Some("Sheet1!A1:B1"), None, 0, 100).unwrap();
    assert!(v["cells"]["A1"].as_str().unwrap().starts_with("<c r=\"A1\""), "{v}");
}

// ---------------------------------------------------------------- rename sheet

#[test]
fn rename_sheet_updates_pivot_sources_and_formulas_everywhere() {
    let b = fixture("WithChartSheet.xlsx");
    // A formula on another sheet and a defined name pointing at Sheet1.
    let (b, _) = xle_agent::add_sheet(
        &b,
        "Totals",
        None,
        None,
        None,
        &[edit("A1", json!("=SUM(Sheet1!C2:C13)")), edit("A2", json!("=INDIRECT(\"Sheet1!C2\")"))],
        true,
    )
    .unwrap();
    let (out, rep) = xle_agent::rename_sheet(&b, "Sheet1", "Data 2024", true).unwrap();
    assert_eq!(rep["sheet_renamed"]["to"], "Data 2024");
    assert!(rep["references_updated"].as_u64().unwrap() >= 4, "{rep}");
    assert_eq!(rep["text_mentions"], json!(["Totals!A2"]));
    let mut w = xle_core::Workbook::open(out.clone()).unwrap();
    assert_eq!(w.sheet_names()[0], "Data 2024");
    assert_eq!(w.get_cell("Totals", "A1").unwrap().formula.as_deref(), Some("SUM('Data 2024'!C2:C13)"));
    assert_eq!(w.get_cell("Totals", "A2").unwrap().formula.as_deref(), Some("INDIRECT(\"Sheet1!C2\")"));
    for pc in w.pivot_caches().unwrap() {
        if let xle_core::PivotSource::Range { sheet, .. } = pc.source {
            assert_eq!(sheet, "Data 2024");
        }
    }
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert!(d["verdict"].as_str().unwrap().starts_with("Sheet renamed: Sheet1 → 'Data 2024'"));
    // A rename done badly (sheet renamed, references not) is caught by the diff.
    let mut bad = xle_core::Workbook::open(b.clone()).unwrap();
    bad.rename_sheet("Sheet1", "Data 2024").unwrap();
    let good = bad.save().unwrap();
    let totals = xle_core::Workbook::open(good.clone())
        .unwrap()
        .sheets()
        .iter()
        .find(|s| s.name == "Totals")
        .unwrap()
        .part
        .clone()
        .unwrap();
    let broken = rewrite(&good, &totals, |s| {
        assert!(s.contains("'Data 2024'!C2:C13"));
        s.replace("'Data 2024'!C2:C13", "Sheet1!C2:C13")
    });
    let d = xle_agent::diff(&b, &broken, 10).unwrap();
    assert_eq!(d["cells_changed"], 1, "{}", d["verdict"]);
    assert!(d["cells"].to_string().contains("Totals!A1"), "{d}");
}

fn rewrite(bytes: &[u8], name: &str, f: impl Fn(&str) -> String) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut w = zip::ZipWriter::new(Cursor::new(vec![]));
    for i in 0..z.len() {
        let mut e = z.by_index(i).unwrap();
        let n = e.name().unwrap().to_string();
        let mut data = vec![];
        e.read_to_end(&mut data).unwrap();
        if n == name {
            data = f(&String::from_utf8(data).unwrap()).into_bytes();
        }
        w.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(&data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[test]
fn rename_sheet_refuses_bad_names_and_collisions() {
    let b = fixture("WithChartSheet.xlsx");
    for (old, new, why) in [
        ("Sheet1", "Sheet2", "already exists"),
        ("Sheet1", "sheet2", "already exists"),
        ("Sheet1", "a/b", "invalid sheet name"),
        ("Sheet1", "Sheet1", "already named"),
        ("Nope", "X", "not found"),
    ] {
        let e = xle_agent::rename_sheet(&b, old, new, true).unwrap_err();
        assert!(e.0.contains(why), "{old}->{new}: {e}");
    }
    // Case-only rename is allowed.
    let (out, _) = xle_agent::rename_sheet(&b, "Sheet1", "SHEET1", true).unwrap();
    assert_eq!(xle_core::Workbook::open(out).unwrap().sheet_names()[0], "SHEET1");
}

#[test]
fn corpus_rename_every_sheet_is_lossless_or_refused() {
    for (n, b) in corpus_files() {
        let names = xle_core::Workbook::open(b.clone()).unwrap().sheet_names();
        for s in names.iter().take(12) {
            match xle_agent::rename_sheet(&b, s, "Renamed it's", true) {
                Ok((out, _)) => {
                    let d = xle_agent::diff(&b, &out, 0).unwrap();
                    assert_eq!(d["lossless"], true, "{n} {s}: {}", d["verdict"]);
                    // Nothing still names the old sheet as a reference prefix (outside text literals).
                    let mut w = xle_core::Workbook::open(out).unwrap();
                    for sh in w.sheet_names() {
                        let Ok(cells) = w.cells(&sh) else { continue };
                        for (at, c) in cells {
                            if let Some(f) = c.formula {
                                assert!(
                                    xle_core::refs::rename_sheet(&f, s, "zz").is_none(),
                                    "{n}: {sh}!{} still refers to {s}: {f}",
                                    at.to_a1()
                                );
                            }
                        }
                    }
                }
                Err(e) => assert!(e.0.contains("refused"), "{n} {s}: {e}"),
            }
        }
    }
}
