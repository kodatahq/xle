//! Insert > Table: create tables from a range or one cell, totals row, refusals, lossless check.

use serde_json::{json, Value};
use xle_agent::edit::EditSpec;
use xle_core::{CellValue, Workbook};

fn book() -> Vec<u8> {
    let rows = json!([["Region", "Rep", "Amount"], ["North", "Ann", 100], ["South", "Bob", 250], ["East", "Cy", 75]]);
    let e = |c: &str, v: Value| EditSpec { target: c.into(), sheet: None, value: v, style: None };
    xle_agent::layout::create(&["Sales".into()], &[e("Sales!A1:C4", rows), e("Sales!F1", json!("note"))]).unwrap().1
}

fn table(bytes: &[u8], args: Value) -> Result<(Vec<u8>, Value), String> {
    xle_agent::call("table", &[bytes], &args).map(|r| (r.bytes.unwrap(), r.json)).map_err(|e| e.0)
}

fn lossless(before: &[u8], after: &[u8]) -> Value {
    xle_agent::diff::diff_allow(before, after, 0, &["tableParts".into(), "tables".into()]).unwrap()
}

#[test]
fn range_becomes_a_table_readable_by_name() {
    let b0 = book();
    let (b1, rep) = table(&b0, json!({"target": "Sales!A1:C4", "name": "Deals"})).unwrap();
    assert_eq!(rep["table_created"]["ref"], "A1:C4");
    assert_eq!(rep["table_created"]["columns"], json!(["Region", "Rep", "Amount"]));
    let mut wb = Workbook::open(b1.clone()).unwrap();
    let t = &wb.tables().unwrap()[0];
    assert_eq!((t.name.as_str(), t.range.to_a1(), t.id), ("Deals", "A1:C4".to_string(), 1));
    let x = String::from_utf8(wb.read_part(&t.part.clone()).unwrap().unwrap()).unwrap();
    assert!(x.contains("<autoFilter ref=\"A1:C4\"/>") && x.contains("TableStyleMedium2"), "{x}");
    let d = lossless(&b0, &b1);
    assert_eq!(d["lossless"], json!(true), "{d}");
    assert_eq!(d["cells"].as_array().map(|a| a.len()), Some(0), "no cell changes: {d}");
    // Structured references work right away.
    let r = xle_agent::call(
        "calc",
        &[&b1],
        &json!({"edits": [{"cell": "Sales!E1", "formula": "SUM(Deals[Amount])"}], "targets": ["Sales!E1"]}),
    )
    .unwrap();
    assert_eq!(r.json["cells"][0]["value"].as_f64(), Some(425.0), "{}", r.json);
    let r = xle_agent::call("read", &[&b1], &json!({"target": "Deals[Rep]"})).unwrap();
    assert_eq!(r.json["rows"], json!([["Ann"], ["Bob"], ["Cy"]]));
}

#[test]
fn one_cell_picks_the_block_and_totals_row_sums() {
    let (b1, rep) = table(&book(), json!({"target": "Sales!B3", "totals": true})).unwrap();
    assert_eq!(rep["table_created"]["name"], "Table1");
    assert_eq!(rep["table_created"]["ref"], "A1:C5", "F1 is not next to the block");
    let mut wb = Workbook::open(b1.clone()).unwrap();
    assert_eq!(wb.get_cell("Sales", "A5").unwrap().value, CellValue::String("Total".into()));
    let c5 = wb.get_cell("Sales", "C5").unwrap();
    assert_eq!(c5.formula.as_deref(), Some("SUBTOTAL(109,Table1[Amount])"));
    assert_eq!(c5.value, CellValue::Number(425.0), "totals computed and stored");
    let t = &wb.tables().unwrap()[0];
    assert_eq!((t.totals_rows, t.range.to_a1()), (1, "A1:C5".to_string()));
    let x = String::from_utf8(wb.read_part(&t.part.clone()).unwrap().unwrap()).unwrap();
    assert!(x.contains("<autoFilter ref=\"A1:C4\"/>"), "filter excludes the totals row: {x}");
    assert!(x.contains("totalsRowLabel=\"Total\"") && x.contains("totalsRowFunction=\"sum\""), "{x}");
    // A second table gets the next id and name; the sheet lists both.
    let b1b =
        xle_agent::call("set", &[&b1], &json!({"edits": [{"cell": "Sales!H1:I2", "value": [["K", "V"], ["a", 1]]}]}))
            .unwrap()
            .bytes
            .unwrap();
    let (b2, rep) = table(&b1b, json!({"target": "Sales!H1:I2"})).unwrap();
    assert_eq!(rep["table_created"]["name"], "Table2");
    let mut wb = Workbook::open(b2).unwrap();
    let ids: Vec<u32> = wb.tables().unwrap().iter().map(|t| t.id).collect();
    assert_eq!(ids, vec![1, 2]);
    let sx = String::from_utf8(wb.read_part("xl/worksheets/sheet1.xml").unwrap().unwrap()).unwrap();
    assert!(sx.contains("<tableParts count=\"2\">"), "{sx}");
}

#[test]
fn numeric_headers_become_text() {
    let (b1, rep) = table(&book(), json!({"target": "Sales!A2:C4"})).unwrap();
    assert_eq!(rep["table_created"]["columns"], json!(["North", "Ann", "100"]));
    let mut wb = Workbook::open(b1).unwrap();
    assert_eq!(wb.get_cell("Sales", "C2").unwrap().value, CellValue::String("100".into()));
}

#[test]
fn refusals() {
    let b = book();
    let (b1, _) = table(&b, json!({"target": "Sales!A1:C4", "name": "Deals"})).unwrap();
    assert!(table(&b1, json!({"target": "Sales!B2:C6"})).unwrap_err().contains("overlaps table Deals"));
    assert!(table(&b1, json!({"target": "Sales!E10:F12", "name": "deals"})).is_err(), "duplicate name");
    assert!(table(&b, json!({"target": "Sales!A1:C4", "name": "Bad Name"}))
        .unwrap_err()
        .contains("invalid table name"));
    assert!(table(&b, json!({"target": "Sales!A1:C4", "name": "A1"})).is_err());
    assert!(table(&b, json!({"target": "Sales!A1:D4"})).unwrap_err().contains("empty"), "D1 is empty");
    assert!(table(&b, json!({"target": "Sales!A1:C1"})).unwrap_err().contains("data row"));
    assert!(table(&b, json!({"target": "Sales!A1:C4", "style": "Fancy"}))
        .unwrap_err()
        .contains("built-in table style"));
    // Totals row needs the row under the data to be empty.
    let b2 =
        xle_agent::call("set", &[&b], &json!({"edits": [{"cell": "Sales!B5", "value": "x"}]})).unwrap().bytes.unwrap();
    assert!(table(&b2, json!({"target": "Sales!A1:C4", "totals": true})).unwrap_err().contains("not empty"));
    // Duplicate column names.
    let b3 = xle_agent::call("set", &[&b], &json!({"edits": [{"cell": "Sales!C1", "value": "region"}]}))
        .unwrap()
        .bytes
        .unwrap();
    assert!(table(&b3, json!({"target": "Sales!A1:C4"})).unwrap_err().contains("twice"));
    // Merged cells.
    let b4 =
        xle_agent::call("merge", &[&b], &json!({"targets": ["Sales!A3:A4"], "discard": true})).unwrap().bytes.unwrap();
    assert!(table(&b4, json!({"target": "Sales!A1:C4"})).unwrap_err().contains("merged"));
}

#[test]
fn corpus_sheet_with_tables_gets_another() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/.cache/poi_dv_table_range.xlsx");
    let Ok(b) = std::fs::read(p) else { return };
    let mut wb = Workbook::open(b.clone()).unwrap();
    let before = wb.tables().unwrap();
    let max_id = before.iter().map(|t| t.id).max().unwrap();
    let sheet = wb.sheet_names()[0].clone();
    let b2 = xle_agent::call(
        "set",
        &[&b],
        &json!({"edits": [{"cell": format!("'{sheet}'!AA1:AB3"), "value": [["Key", "Value"], ["a", 1], ["b", 2]]}]}),
    )
    .unwrap()
    .bytes
    .unwrap();
    let (b3, _) = table(&b2, json!({"target": format!("'{sheet}'!AA1:AB3"), "name": "Added"})).unwrap();
    let mut wb = Workbook::open(b3.clone()).unwrap();
    let after = wb.tables().unwrap();
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(after.iter().find(|t| t.name == "Added").unwrap().id, max_id + 1);
    assert_eq!(lossless(&b2, &b3)["lossless"], json!(true));
}
