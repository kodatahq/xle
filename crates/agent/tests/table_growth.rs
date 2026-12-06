//! Rough edges found demoing the MCP tools on a workbook with an Excel table (`Orders`
//! A1:G12, totals row): table auto-expansion, diff classification of additions, `check`
//! labels for table rows, and number display in `calc` / `goal_seek`.

use serde_json::{json, Value};
use std::path::PathBuf;
use xle_core::{CellValue, Workbook};

fn orders() -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/orders-table.xlsx")).unwrap()
}

fn call(op: &str, inputs: &[&[u8]], args: Value) -> xle_agent::CallResult {
    xle_agent::call(op, inputs, &args).unwrap_or_else(|e| panic!("{op}: {}", e.0))
}

/// `set` as the MCP tool runs it: the formula results are computed and stored too.
fn set(b: &[u8], mut args: Value) -> (Vec<u8>, Value, String) {
    args["calc"] = json!(true);
    let r = call("set", &[b], args);
    (r.bytes.unwrap(), r.json, r.text)
}

/// The demo edit: a VAT column right of the table.
fn vat_edits() -> Value {
    let f: Vec<String> = (2..=11).map(|r| format!("=G{r}*1.2")).collect();
    json!([{"cell": "Sheet1!H1", "value": "Incl. VAT"}, {"cell": "Sheet1!H2:H11", "value": f}])
}

fn table_xml(b: &[u8]) -> String {
    let mut wb = Workbook::open(b.to_vec()).unwrap();
    let t = wb.tables().unwrap()[0].clone();
    String::from_utf8(wb.read_part(&t.part).unwrap().unwrap()).unwrap()
}

// ------------------------------------------------------------------ 1. table grows

#[test]
fn writing_right_of_a_table_grows_it() {
    let b0 = orders();
    let (b1, rep, text) = set(&b0, json!({"edits": vat_edits()}));
    assert_eq!(rep["tables_extended"][0]["to"], "A1:H12", "{rep}");
    assert!(text.contains("table Orders extended to Sheet1!A1:H12"), "{text}");
    let mut wb = Workbook::open(b1.clone()).unwrap();
    let t = wb.tables().unwrap()[0].clone();
    assert_eq!(t.range.to_a1(), "A1:H12");
    assert_eq!(t.columns.last().map(String::as_str), Some("Incl. VAT"));
    let x = table_xml(&b1);
    assert!(x.contains(r#"<autoFilter ref="A1:H11"/>"#), "{x}");
    assert!(
        x.contains(r#"<tableColumns count="8">"#) && x.contains(r#"<tableColumn id="8" name="Incl. VAT"/>"#),
        "{x}"
    );
    // The totals row keeps its sum; the new column's totals cell stays empty.
    assert!(x.contains(r#"name="Total" totalsRowFunction="sum""#), "{x}");
    assert_eq!(wb.get_cell("Sheet1", "H12").unwrap().value, CellValue::Empty);
    // Structured references see the new column and keep their values.
    let r = call(
        "calc",
        &[&b1],
        json!({"edits": [{"cell": "Sheet1!J1", "formula": "SUM(Orders[Incl. VAT])"},
                         {"cell": "Sheet1!J2", "formula": "SUMIFS(Orders[Total],Orders[Product],\"Laptop\")"}],
               "targets": ["Sheet1!J1", "Sheet1!J2", "Sheet1!G12"]}),
    );
    let v = |i: usize| r.json["cells"][i]["value"].as_f64().unwrap();
    assert!((v(0) - 13373.0 * 1.2).abs() < 1e-6, "{}", r.json);
    assert_eq!((v(1), v(2)), (5995.0, 13373.0), "{}", r.json);
    // The diff explains the table change instead of flagging it.
    let d = xle_agent::diff(&b0, &b1, 0).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert!(
        d["verdict"].as_str().unwrap().contains(r#"Table Orders grew A1:G12 → A1:H12 (column "Incl. VAT" added)"#),
        "{}",
        d["verdict"]
    );
}

#[test]
fn extend_tables_false_leaves_the_table() {
    let (b1, rep, _) = set(&orders(), json!({"edits": vat_edits(), "extend_tables": false}));
    assert!(rep.get("tables_extended").is_none(), "{rep}");
    let mut wb = Workbook::open(b1).unwrap();
    assert_eq!(wb.tables().unwrap()[0].range.to_a1(), "A1:G12");
}

#[test]
fn new_column_names_follow_excel() {
    // No header: ColumnN, written into the header cell. A repeated name: made unique.
    let (b1, rep, _) = set(&orders(), json!({"edits": [{"cell": "Sheet1!H3", "value": 1}]}));
    let mut wb = Workbook::open(b1).unwrap();
    assert_eq!(wb.tables().unwrap()[0].columns[7], "Column8", "{rep}");
    assert_eq!(wb.get_cell("Sheet1", "H1").unwrap().value, CellValue::String("Column8".into()));
    let (b2, _, text) = set(&orders(), json!({"edits": [{"cell": "Sheet1!H1", "value": "total"}]}));
    let mut wb = Workbook::open(b2).unwrap();
    assert_eq!(wb.tables().unwrap()[0].columns[7], "total2");
    assert!(text.contains("unique name"), "{text}");
    // A header that is a formula: not extended, and the report says why.
    let (b3, _, text) = set(&orders(), json!({"edits": [{"cell": "Sheet1!H1", "value": "=\"VAT\""}]}));
    assert_eq!(Workbook::open(b3).unwrap().tables().unwrap()[0].range.to_a1(), "A1:G12");
    assert!(text.contains("was not extended"), "{text}");
    // A text typed in the totals row of the new column becomes its totals label.
    let (b4, _, _) = set(
        &orders(),
        json!({"edits": [{"cell": "Sheet1!H1", "value": "Note"}, {"cell": "Sheet1!H12", "value": "n/a"}]}),
    );
    assert!(table_xml(&b4).contains(r#"name="Note" totalsRowLabel="n/a""#), "{}", table_xml(&b4));
    // A cell below the totals row or two columns away does not grow the table.
    let (b5, rep, _) =
        set(&orders(), json!({"edits": [{"cell": "Sheet1!A13", "value": 1}, {"cell": "Sheet1!I2", "value": 1}]}));
    assert!(rep.get("tables_extended").is_none(), "{rep}");
    assert_eq!(Workbook::open(b5).unwrap().tables().unwrap()[0].range.to_a1(), "A1:G12");
}

#[test]
fn writing_below_a_table_without_totals_adds_rows() {
    let e = |c: &str, v: Value| xle_agent::edit::EditSpec { target: c.into(), sheet: None, value: v, style: None };
    let (_, b, _) = xle_agent::layout::create(
        &["S".into()],
        &[
            e("S!A1:B3", json!([["Item", "Qty"], ["a", 1], ["b", 2]])),
            e("S!D1", json!("=SUMIFS(T[Qty],T[Item],\"c\")")),
        ],
    )
    .unwrap();
    let b = call("table", &[&b], json!({"target": "S!A1:B3", "name": "T"})).bytes.unwrap();
    let (b1, rep, text) = set(&b, json!({"edits": [{"cell": "S!A4:B4", "value": ["c", 5]}]}));
    assert_eq!(rep["tables_extended"][0]["rows_added"], 1, "{rep}");
    assert!(text.contains("table T extended to S!A1:B4"), "{text}");
    let mut wb = Workbook::open(b1.clone()).unwrap();
    assert_eq!(wb.tables().unwrap()[0].range.to_a1(), "A1:B4");
    // The cached result of a formula over the table includes the new row.
    assert_eq!(wb.get_cell("S", "D1").unwrap().value, CellValue::Number(5.0));
}

// ------------------------------------------------------------------ 2. diff of additions

/// The demo's other edits, done with xle: a sheet, a name, notes, a chart, panes, widths,
/// a conditional format and a validation rule.
fn demo_edits(b0: &[u8]) -> Vec<u8> {
    let step = |b: &[u8], op: &str, args: Value| call(op, &[b], args).bytes.unwrap();
    let mut b = step(
        b0,
        "add_sheet",
        json!({"name": "Settings", "edits": [{"cell": "A1:B2", "value": [["Setting", "Value"], ["VAT rate", 0.2]]}]}),
    );
    b = step(&b, "define_name", json!({"name": "VATRate", "refers_to": "Settings!$B$2"}));
    b = step(&b, "note", json!({"cell": "Settings!B2", "text": "Input"}));
    b = step(&b, "note", json!({"cell": "Sheet1!G1", "text": "Quantity × unit price"}));
    b = step(&b, "chart", json!({"type": "bar", "data": "Sheet1!D1:E11", "at": "Settings!D2"}));
    b = step(&b, "freeze", json!({"cell": "A2", "sheet": "Sheet1"}));
    b = step(&b, "columns", json!({"targets": ["Sheet1!A:G"], "autofit": true}));
    b = step(&b, "cond_format", json!({"targets": ["Sheet1!G2:G11"], "data_bar": true}));
    b = step(&b, "validate", json!({"targets": ["Sheet1!E2:E11"], "whole": "between 1 and 1000"}));
    b
}

#[test]
fn file_diff_lists_additions_without_attention() {
    let b0 = orders();
    let b1 = demo_edits(&b0);
    let d = xle_agent::diff(&b0, &b1, 10).unwrap();
    let v = d["verdict"].as_str().unwrap();
    assert_eq!(d["lossless"], true, "{v}");
    assert!(!v.contains("ATTENTION"), "{v}");
    assert!(v.contains("New sheet(s): Settings") && v.contains("Added name VATRate"), "{v}");
    assert!(v.contains("Parts added: chart xl/charts/chart1.xml") && v.contains("notes xl/comments"), "{v}");
    assert!(v.contains("frozen panes: none → A2") && v.contains("data validation: 0 → 1"), "{v}");
    let text = xle_agent::diff::diff_text(&d);
    assert!(text.contains("part xl/workbook.xml: added sheet Settings; added name VATRate (expected)"), "{text}");
    // No empty before/after excerpts.
    assert!(!text.lines().any(|l| l.trim() == "-" || l.trim() == "+"), "{text}");
}

#[test]
fn file_diff_still_flags_changes_to_what_was_there() {
    let b1 = demo_edits(&orders());
    // An existing name pointed elsewhere.
    let b2 = call("define_name", &[&b1], json!({"name": "VATRate", "refers_to": "Settings!$B$1", "force": true}))
        .bytes
        .unwrap();
    let d = xle_agent::diff(&b1, &b2, 10).unwrap();
    assert_eq!(d["lossless"], false, "{}", d["verdict"]);
    assert!(d["verdict"].as_str().unwrap().contains("ATTENTION: xl/workbook.xml changed"), "{}", d["verdict"]);
    // A validation rule removed.
    let b3 = call("validate", &[&b1], json!({"targets": ["Sheet1!E2:E11"], "remove": true})).bytes.unwrap();
    let d = xle_agent::diff(&b1, &b3, 10).unwrap();
    assert_eq!(d["lossless"], false, "{}", d["verdict"]);
    let text = xle_agent::diff::diff_text(&d);
    assert!(text.contains("sheet Sheet1 non-cell XML: data validation: 1 → 0"), "{text}");
    assert!(!text.lines().any(|l| l.trim() == "-" || l.trim() == "+"), "{text}");
}

// ------------------------------------------------------------------ 3. check labels

#[test]
fn check_names_table_rows_by_column() {
    let b0 = orders();
    let (b1, _, _) = set(&b0, json!({"edits": vat_edits()}));
    let r = call("check", &[&b1, &b0], json!({}));
    let t = r.text;
    assert!(t.contains(r#"Sheet1!H2:H11 "Orders rows 2-11: Incl. VAT" ← Quantity (+), Unit price (+)"#), "{t}");
    assert!(
        t.contains(
            "2 input(s) in 20 cell(s) move the results: Orders[Quantity] (10 cells), Orders[Unit price] (10 cells)"
        ),
        "{t}"
    );
    assert!(!t.contains("Laptop"), "rows are not named by a product: {t}");
}

// ------------------------------------------------------------------ 4. numbers shown

#[test]
fn calc_shows_15_significant_digits() {
    let (b1, _, _) = set(&orders(), json!({"edits": vat_edits()}));
    let r = call(
        "calc",
        &[&b1],
        json!({"targets": ["Sheet1!J1"], "edits": [{"cell": "Sheet1!J1", "formula": "3597*1.055"}]}),
    );
    assert!(r.text.contains("→ 3794.835"), "{}", r.text);
    assert!(!r.text.contains("3794.8349999"), "{}", r.text);
    // Full precision stays in the JSON.
    assert_eq!(r.json["cells"][0]["value"].as_f64(), Some(3597.0 * 1.055));
}

#[test]
fn goal_seek_on_a_whole_number_shows_the_nearest_whole_values() {
    let (b1, _, _) = set(&orders(), json!({"edits": vat_edits()}));
    let r = call("goal_seek", &[&b1], json!({"set_cell": "Sheet1!H2", "to": 5000, "changing": "Sheet1!E2"}));
    let x = r.json["value"].as_f64().unwrap();
    assert!((x * 1199.0 * 1.2 - 5000.0).abs() < 1e-6, "the solve is unchanged: {}", r.json);
    assert!(
        r.text.contains("Sheet1!E2 held a whole number; nearest whole values: 3 gives 4316.4, 4 gives 5755.2"),
        "{}",
        r.text
    );
    // A fractional input gets no such note.
    let (b2, _, _) = set(&b1, json!({"edits": [{"cell": "Sheet1!F2", "value": 1199.5}]}));
    let r = call("goal_seek", &[&b2], json!({"set_cell": "Sheet1!H2", "to": 5000, "changing": "Sheet1!F2"}));
    assert!(!r.text.contains("whole"), "{}", r.text);
}
