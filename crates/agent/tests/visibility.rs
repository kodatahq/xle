//! Hide/show rows, columns and sheets; row heights; what `features` reports.

use serde_json::{json, Value};
use xle_agent::edit::EditSpec;
use xle_core::Workbook;

fn book() -> Vec<u8> {
    let e = |c: &str, v: Value| EditSpec { target: c.into(), sheet: None, value: v, style: None };
    xle_agent::layout::create(
        &["Summary".into(), "Data".into(), "Lists".into()],
        &[e("Data!A1:B4", json!([["k", "v"], ["a", 1], ["b", 2], ["c", 3]])), e("Summary!A1", json!("=SUM(Data!B:B)"))],
    )
    .unwrap()
    .1
}

fn call(op: &str, bytes: &[u8], args: Value) -> Result<(Vec<u8>, Value), String> {
    xle_agent::call(op, &[bytes], &args).map(|r| (r.bytes.unwrap(), r.json)).map_err(|e| e.0)
}

fn sheet_xml(bytes: &[u8], part: &str) -> String {
    String::from_utf8(Workbook::open(bytes.to_vec()).unwrap().read_part(part).unwrap().unwrap()).unwrap()
}

fn verdict(a: &[u8], b: &[u8], allow: &[&str]) -> String {
    let allow: Vec<String> = allow.iter().map(|s| s.to_string()).collect();
    xle_agent::diff::diff_allow(a, b, 0, &allow).unwrap()["verdict"].as_str().unwrap().to_string()
}

#[test]
fn rows_hide_show_height_round_trip() {
    let b0 = book();
    // Rows 2:3 hold cells; 8:9 hold nothing and get empty row elements.
    let (b1, rep) = call("rows", &b0, json!({"targets": ["Data!2:3", "Data!8:9"], "hidden": true})).unwrap();
    assert!(rep["layout"][0].as_str().unwrap().contains("hidden (2 row(s) changed)"), "{rep}");
    let x = sheet_xml(&b1, "xl/worksheets/sheet2.xml");
    assert!(x.contains("<row r=\"2\"") && x.contains("hidden=\"1\""), "{x}");
    assert!(x.contains("<row r=\"8\" hidden=\"1\"/><row r=\"9\" hidden=\"1\"/>"), "{x}");
    assert!(verdict(&b0, &b1, &["rows"]).contains("Nothing else changed"));
    // Cells are unchanged and still read.
    let r = xle_agent::call("read", &[&b1], &json!({"target": "Data!A2:B3"})).unwrap();
    assert_eq!(r.json["rows"], json!([["a", 1], ["b", 2]]));
    // features lists them.
    let f = xle_agent::call("features", &[&b1], &json!({"sheet": "Data", "only": ["sheet"]})).unwrap();
    assert!(f.text.contains("hidden_rows=2:3, 8:9"), "{}", f.text);
    // Height, then reset everything: the original bytes come back.
    let (b2, _) = call("rows", &b1, json!({"targets": ["Data!1"], "height": 30})).unwrap();
    assert!(sheet_xml(&b2, "xl/worksheets/sheet2.xml").contains("ht=\"30\" customHeight=\"1\""));
    let (b3, _) = call("rows", &b2, json!({"targets": ["Data!1"], "height": "default"})).unwrap();
    let (b4, _) = call("rows", &b3, json!({"targets": ["Data!2:3", "Data!8:9"], "hidden": false})).unwrap();
    assert_eq!(sheet_xml(&b4, "xl/worksheets/sheet2.xml"), sheet_xml(&b0, "xl/worksheets/sheet2.xml"));
    // Refusals.
    assert!(call("rows", &b0, json!({"targets": ["Data!1"], "height": 500})).unwrap_err().contains("409"));
    assert!(call("rows", &b0, json!({"targets": ["Data!1:300000"], "hidden": true})).unwrap_err().contains("at most"));
    assert!(call("rows", &b0, json!({"targets": ["Data!x"], "hidden": true})).is_err());
    assert!(call("rows", &b0, json!({"targets": ["Data!1"]})).is_err());
}

#[test]
fn columns_hidden_are_listed() {
    let (b1, _) = call("columns", &book(), json!({"targets": ["Data!B", "Data!D:E"], "hidden": true})).unwrap();
    let f = xle_agent::call("features", &[&b1], &json!({"sheet": "Data", "only": ["sheet"]})).unwrap();
    assert!(f.text.contains("hidden_columns=B, D:E"), "{}", f.text);
}

#[test]
fn sheets_hide_show_and_active_tab() {
    let b0 = book();
    // Summary is the active (first) sheet: hiding it activates Data.
    let (b1, rep) = call("sheet_visibility", &b0, json!({"sheet": "Summary", "state": "hidden"})).unwrap();
    assert!(rep["layout"][0].as_str().unwrap().contains("Data is now the active sheet"), "{rep}");
    let wbx = sheet_xml(&b1, "xl/workbook.xml");
    assert!(wbx.contains("activeTab=\"1\""), "{wbx}");
    assert!(wbx.contains("<sheet name=\"Summary\" sheetId=\"1\" r:id=\"rId1\" state=\"hidden\"/>"), "{wbx}");
    assert!(sheet_xml(&b1, "xl/worksheets/sheet2.xml").contains("tabSelected=\"1\""));
    assert!(!sheet_xml(&b1, "xl/worksheets/sheet1.xml").contains("tabSelected"));
    assert!(verdict(&b0, &b1, &["sheetState", "sheetViews"]).contains("Nothing else changed"));
    let wb = Workbook::open(b1.clone()).unwrap();
    assert_eq!(wb.sheets()[0].state, "hidden");
    // Formulas on a hidden sheet still compute.
    let r = xle_agent::call("calc", &[&b1], &json!({"targets": ["Summary!A1"]})).unwrap();
    assert_eq!(r.json["cells"][0]["value"].as_f64(), Some(6.0), "{}", r.json);
    // Very hidden, then visible again.
    let (b2, _) = call("sheet_visibility", &b1, json!({"sheet": "Lists", "state": "veryHidden"})).unwrap();
    assert!(sheet_xml(&b2, "xl/workbook.xml").contains("state=\"veryHidden\""));
    // The last visible sheet cannot be hidden.
    assert!(call("hide_sheet", &b2, json!({"sheet": "Data"})).unwrap_err().contains("visible"));
    let (b3, _) = call("show_sheet", &b2, json!({"sheet": "Lists"})).unwrap();
    let (b4, _) = call("show_sheet", &b3, json!({"sheet": "Summary"})).unwrap();
    let wb = Workbook::open(b4).unwrap();
    assert!(wb.sheets().iter().all(|s| s.state == "visible"));
    assert!(call("sheet_visibility", &b0, json!({"sheet": "Nope", "state": "hidden"})).is_err());
    assert!(call("sheet_visibility", &b0, json!({"sheet": "Data", "state": "gone"})).is_err());
}
