//! Workbooks from scratch, basic styles and sheet layout (widths, freeze, merge).
//! Corpus tests run when `corpus/.cache` is present (corpus/fetch.sh).

use serde_json::{json, Value};
use std::io::{Cursor, Read};
use std::path::PathBuf;
use xle_agent::edit::EditSpec;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(root().join("tests/fixtures").join(name)).unwrap()
}
fn corpus_files() -> Vec<(String, Vec<u8>)> {
    let d = root().join("corpus/.cache");
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            // The two huge files are covered by bench/corpus_writes.py.
            if (n.ends_with(".xlsx") || n.ends_with(".xlsm")) && !n.contains("huge") && !n.contains("large") {
                out.push((n, std::fs::read(e.path()).unwrap()));
            }
        }
    }
    out.sort();
    out
}
fn edit(cell: &str, value: Value) -> EditSpec {
    EditSpec { target: cell.into(), sheet: None, value, style: None }
}
fn part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut f = z.by_name(name).unwrap();
    let mut s = String::new();
    f.read_to_string(&mut s).unwrap();
    s
}
/// Lossless check allowing the sheet settings the operation says it changed.
fn check(before: &[u8], after: &[u8], rep: &Value) -> Value {
    let allow: Vec<String> =
        rep["settings_changed"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
    xle_agent::diff::diff_allow(before, after, 10, &allow).unwrap()
}
fn call(op: &str, inputs: &[&[u8]], args: Value) -> xle_agent::CallResult {
    xle_agent::call(op, inputs, &args).unwrap_or_else(|e| panic!("{op}: {e}"))
}

#[test]
fn create_writes_cells_and_checks_against_blank() {
    let edits = vec![
        edit("Data!A1", json!("Region")),
        edit("Data!B1", json!("Sales")),
        edit("Data!A2", json!("North")),
        edit("Data!B2", json!(1200.5)),
        edit("Summary!B1", json!("=SUM(Data!B:B)")),
        edit("A3", json!("bare cell goes to the first sheet")),
    ];
    let (blank, out, rep) = xle_agent::layout::create(&["Summary".into(), "Data".into()], &edits).unwrap();
    assert_eq!(rep["cells_set"], 6);
    let d = xle_agent::diff(&blank, &out, 50).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    let mut wb = xle_core::Workbook::open(out.clone()).unwrap();
    assert_eq!(wb.sheet_names(), vec!["Summary", "Data"]);
    assert_eq!(wb.get_cell("Summary", "B1").unwrap().formula.as_deref(), Some("SUM(Data!B:B)"));
    assert!(matches!(wb.get_cell("Summary", "A3").unwrap().value, xle_core::CellValue::String(_)));
    assert!(part(&out, "xl/workbook.xml").contains("fullCalcOnLoad=\"1\""));
    // The call API does the same.
    let r = call("create", &[], json!({"sheets": ["S"], "edits": [{"cell": "A1", "value": 1}]}));
    assert_eq!(r.json["cells_set"], 1);
}

#[test]
fn styles_size_font_align_wrap_border() {
    let (_, b, _) = xle_agent::layout::create(&[], &[edit("A1", json!("Title"))]).unwrap();
    let r = call(
        "style",
        &[&b],
        json!({"targets": ["Sheet1!A1:C1"], "style": {"bold": true, "size": 16, "font": "Arial", "align": "center",
               "valign": "center", "wrap": true, "border": "medium", "border_color": "gray", "border_sides": ["bottom"],
               "number_format": "percent1"}}),
    );
    let out = r.bytes.unwrap();
    let st = part(&out, "xl/styles.xml");
    assert!(st.contains(r#"<sz val="16"/>"#) && st.contains(r#"<name val="Arial"/>"#), "{st}");
    assert!(st.contains(r#"<alignment horizontal="center" vertical="center" wrapText="1"/>"#), "{st}");
    assert!(st.contains(r#"<left/><right/><top/><bottom style="medium">"#), "{st}");
    assert!(st.contains(r#"formatCode="0.0%""#), "{st}");
    assert!(r.text.contains("formatted 3 cell(s)"), "{}", r.text);
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    // Unknown keys and bad values are refused with the list of keys.
    let e = xle_agent::call("style", &[&b], &json!({"targets": ["A1"], "style": {"colour": "red"}})).err().unwrap();
    assert!(e.to_string().contains("border_sides"), "{e}");
    assert!(xle_agent::call("style", &[&b], &json!({"targets": ["A1"], "style": {"align": "middle-ish"}})).is_err());
}

#[test]
fn column_widths_autofit_hide() {
    let (_, b, _) = xle_agent::layout::create(
        &[],
        &[edit("A1", json!("A rather long header text")), edit("B1", json!(3)), edit("B2", json!(1234567.5))],
    )
    .unwrap();
    let r = call("columns", &[&b], json!({"targets": ["A:A"], "width": 30}));
    let w = r.bytes.clone().unwrap();
    assert!(part(&w, "xl/worksheets/sheet1.xml")
        .contains(r#"<cols><col min="1" max="1" width="30" customWidth="1"/></cols>"#));
    // A width for a column that had the default is an addition: a plain diff describes it too.
    let strict = xle_agent::diff(&b, &w, 10).unwrap();
    assert_eq!(strict["lossless"], true, "{}", strict["verdict"]);
    assert!(strict["verdict"].as_str().unwrap().contains("column widths: A default→30"), "{}", strict["verdict"]);
    let d = check(&b, &w, &r.json);
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert!(d["verdict"].as_str().unwrap().contains("column widths: A default→30"), "{}", d["verdict"]);
    // Reset back to default removes the record and gives back the original sheet.
    let back = call("columns", &[&w], json!({"targets": ["A"], "width": "default"})).bytes.unwrap();
    assert_eq!(part(&back, "xl/worksheets/sheet1.xml"), part(&b, "xl/worksheets/sheet1.xml"));
    let r = call("columns", &[&b], json!({"targets": ["A:B"], "autofit": true}));
    assert!(r.text.contains("A=27") && r.text.contains("B=11"), "{}", r.text);
    let r = call("columns", &[&b], json!({"targets": ["B"], "hidden": true}));
    assert!(part(&r.bytes.unwrap(), "xl/worksheets/sheet1.xml").contains(r#"hidden="1""#));
    assert!(xle_agent::call("columns", &[&b], &json!({"targets": ["A"], "width": 300})).is_err());
}

#[test]
fn freeze_and_unfreeze() {
    let (_, b, _) = xle_agent::layout::create(&[], &[edit("A1", json!("h"))]).unwrap();
    let f = call("freeze", &[&b], json!({"cell": "B3"}));
    assert!(f.text.contains("froze rows 1-2 and column A"), "{}", f.text);
    let fb = f.bytes.unwrap();
    let x = part(&fb, "xl/worksheets/sheet1.xml");
    assert!(
        x.contains(r#"<pane xSplit="1" ySplit="2" topLeftCell="B3" activePane="bottomRight" state="frozen"/>"#),
        "{x}"
    );
    let v = xle_agent::features::features(&fb, None, &[]).unwrap();
    assert!(v.to_string().contains("B3"), "{v}");
    let u = call("freeze", &[&fb], json!({"cell": "none"})).bytes.unwrap();
    assert_eq!(part(&u, "xl/worksheets/sheet1.xml"), part(&b, "xl/worksheets/sheet1.xml"));
}

#[test]
fn merge_refuses_data_loss_and_unmerges() {
    let (_, b, _) =
        xle_agent::layout::create(&[], &[edit("A1", json!("Title")), edit("C1", json!("will be lost"))]).unwrap();
    let e = xle_agent::call("merge", &[&b], &json!({"targets": ["A1:D1"]})).err().unwrap().to_string();
    assert!(e.contains("C1") && e.contains("--discard"), "{e}");
    let r = call("merge", &[&b], json!({"targets": ["A1:D1"], "discard": true, "center": true}));
    assert!(r.text.contains("Sheet1!C1"), "{}", r.text);
    let m = r.bytes.clone().unwrap();
    let x = part(&m, "xl/worksheets/sheet1.xml");
    assert!(x.contains(r#"<mergeCells count="1"><mergeCell ref="A1:D1"/></mergeCells>"#), "{x}");
    let d = check(&b, &m, &r.json);
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    // Overlapping merges are refused; a second, separate one is added.
    assert!(xle_agent::call("merge", &[&m], &json!({"targets": ["B1:B3"]})).is_err());
    let m2 = call("merge", &[&m], json!({"targets": ["A3:B4"]})).bytes.unwrap();
    assert!(part(&m2, "xl/worksheets/sheet1.xml").contains(r#"<mergeCells count="2">"#));
    let u = call("unmerge", &[&m2], json!({"targets": ["A1"]}));
    assert!(u.text.contains("A1:D1 unmerged"), "{}", u.text);
    let ux = part(&u.bytes.unwrap(), "xl/worksheets/sheet1.xml");
    assert!(ux.contains(r#"<mergeCells count="1"><mergeCell ref="A3:B4"/></mergeCells>"#), "{ux}");
}

#[test]
fn merge_inside_a_table_is_refused() {
    let b = fixture("ExcelPivotTableSample.xlsx");
    let e = xle_agent::call("merge", &[&b], &json!({"targets": ["Tabelle1!D2:E2"], "discard": true})).err().unwrap();
    assert!(e.to_string().contains("table"), "{e}");
}

/// Every layout write on every corpus file is lossless (only the named setting changes) or cleanly refused.
#[test]
fn corpus_layout_writes_are_lossless() {
    for (n, b) in corpus_files() {
        let sm = xle_agent::summary(&b, None).unwrap();
        let sheet = sm["sheets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["kind"].as_str().unwrap_or("worksheet") == "worksheet")
            .unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string();
        let q = format!("'{}'", sheet.replace('\'', "''"));
        let ops = [
            ("columns", json!({"targets": [format!("{q}!B:D")], "width": 17.5})),
            ("columns", json!({"targets": [format!("{q}!A:C")], "autofit": true})),
            ("freeze", json!({"cell": format!("{q}!B2")})),
            ("merge", json!({"targets": [format!("{q}!ZX1:ZZ2")]})),
            (
                "style",
                json!({"targets": [format!("{q}!A1:B2")], "style": {"border": "thin", "align": "center", "size": 12}}),
            ),
        ];
        for (op, args) in ops {
            match xle_agent::call(op, &[&b], &args) {
                Ok(r) => {
                    let out = r.bytes.clone().unwrap();
                    let d = check(&b, &out, &r.json);
                    assert_eq!(d["lossless"], true, "{n} {op}: {}", d["verdict"]);
                    xle_core::Workbook::open(out).unwrap();
                }
                Err(e) => {
                    let m = e.to_string();
                    assert!(m.contains("refused") || m.contains("overlaps") || m.contains("styles"), "{n} {op}: {m}");
                }
            }
        }
    }
}

#[test]
fn delete_sheet_refuses_references_and_forces_ref_errors() {
    let (_, b, _) = xle_agent::layout::create(
        &["Summary".into(), "Data".into(), "Notes".into()],
        &[edit("Data!A1", json!(5)), edit("Summary!A1", json!("=Data!A1*2"))],
    )
    .unwrap();
    let e = xle_agent::call("delete_sheet", &[&b], &json!({"sheet": "Data"})).err().unwrap().to_string();
    assert!(e.contains("Summary!A1") && e.contains("--force"), "{e}");
    let r = call("delete_sheet", &[&b], json!({"sheet": "Data", "force": true}));
    assert!(r.text.contains("now #REF!") && r.text.contains("Summary!A1"), "{}", r.text);
    let out = r.bytes.unwrap();
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert!(d["verdict"].as_str().unwrap().starts_with("Sheet deleted: Data"), "{}", d["verdict"]);
    let mut wb = xle_core::Workbook::open(out).unwrap();
    assert_eq!(wb.sheet_names(), vec!["Summary", "Notes"]);
    assert_eq!(wb.get_cell("Summary", "A1").unwrap().formula.as_deref(), Some("#REF!A1*2"));
}

#[test]
fn delete_sheet_with_chart_data_is_refused_and_chart_sheet_goes() {
    let b = fixture("WithChartSheet.xlsx");
    let names = xle_core::Workbook::open(b.clone()).unwrap().sheet_names();
    // Deleting the sheet whose data a chart plots is refused.
    let refused = names
        .iter()
        .filter_map(|n| xle_agent::call("delete_sheet", &[&b], &json!({"sheet": n, "force": true})).err())
        .map(|e| e.to_string())
        .collect::<Vec<_>>();
    assert!(refused.iter().any(|e| e.contains("chart") || e.contains("pivot")), "{refused:?}");
    // Every delete that goes through is lossless apart from the sheet and its parts.
    for n in &names {
        if let Ok(r) = xle_agent::call("delete_sheet", &[&b], &json!({"sheet": n, "force": true})) {
            let out = r.bytes.unwrap();
            let d = xle_agent::diff(&b, &out, 10).unwrap();
            assert_eq!(d["lossless"], true, "{n}: {}", d["verdict"]);
            assert!(!xle_core::Workbook::open(out).unwrap().sheet_names().contains(n));
        }
    }
}
