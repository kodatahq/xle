//! A table's header and totals rows are not data rows. An agent asked "how many orders?"
//! answered 11 for a 10-order table with a totals row, from the overview's sheet row count.

use serde_json::json;
use std::path::PathBuf;

fn demo() -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/orders-demo.xlsx")).unwrap()
}

fn call(op: &str, b: &[u8], args: serde_json::Value) -> xle_agent::CallResult {
    xle_agent::call(op, &[b], &args).unwrap_or_else(|e| panic!("{op}: {}", e.0))
}

#[test]
fn overview_counts_table_data_rows_without_header_and_totals() {
    let r = call("summary", &demo(), json!({}));
    assert!(r.text.contains("table Orders A1:G12 (10 data rows + totals row): Order | Date"), "{}", r.text);
    let t = &r.json["sheets"][0]["tables"][0];
    assert_eq!(t["data_rows"], 10);
    assert_eq!(t["totals_row"], true);
}

#[test]
fn reading_a_whole_table_says_how_many_data_rows_and_leaves_out_totals() {
    let r = call("read", &demo(), json!({"target": "Orders"}));
    assert!(
        r.text.starts_with("Sheet1!A1:G12 (table, 10 data rows; totals row 12 not shown), showing A2:G11"),
        "{}",
        r.text
    );
    assert!(!r.text.contains("13373"), "the totals row must not be read as data: {}", r.text);
    assert_eq!(r.json["data_rows"], 10);
    assert_eq!(r.json["totals_row"], 12);
}

#[test]
fn find_labels_header_and_totals_rows_of_a_table() {
    let r = call("find", &demo(), json!({"terms": ["Total"]}));
    assert!(r.text.contains("Sheet1!1 (matched G1; header row of table Orders)"), "{}", r.text);
    assert!(r.text.contains("Sheet1!12 (matched A12; totals row of table Orders)"), "{}", r.text);
    let r = call("find", &demo(), json!({"terms": ["Laptop"]}));
    assert!(!r.text.contains("row of table"), "data rows carry no role: {}", r.text);
}
