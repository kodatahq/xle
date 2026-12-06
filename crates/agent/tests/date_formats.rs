//! A date written as a value (`{"date": …}`) shows as a date, as it does when typed into Excel:
//! a cell without a date format gets one; a cell that already has one, or an edit that sets its
//! own number format, keeps that format.

use serde_json::{json, Value};
use xle_agent::edit::EditSpec;
use xle_core::Workbook;

fn book() -> Vec<u8> {
    let e = |c: &str, v: Value| EditSpec { target: c.into(), sheet: None, value: v, style: None };
    xle_agent::layout::create(&[], &[e("A1", json!("When")), e("B1", json!(1))]).unwrap().1
}

/// The number format code of a cell (General when it has none).
fn fmt(bytes: &[u8], cell: &str) -> String {
    let mut wb = Workbook::open(bytes.to_vec()).unwrap();
    let st = wb.styles().unwrap();
    let Some(x) = wb.effective_style("Sheet1", cell).unwrap() else { return "General".into() };
    let id = st.xfs[x as usize].num_fmt;
    match id {
        0 => "General".into(),
        14 => "m/d/yyyy".into(),
        _ => st.num_fmts.get(&id).cloned().unwrap_or(format!("builtin {id}")),
    }
}

fn set(bytes: &[u8], edits: Value) -> Vec<u8> {
    xle_agent::call("set", &[bytes], &json!({ "edits": edits })).unwrap().bytes.unwrap()
}

#[test]
fn dates_get_a_date_format() {
    let b = set(
        &book(),
        json!([
            {"cell": "A2", "value": {"date": "2025-01-31"}},
            {"cell": "A3", "value": {"date": "2025-01-31T13:30:00"}},
            {"cell": "A4:A5", "value": [{"date": "2025-03-01"}, {"date": "2025-03-02"}]},
            {"cell": "A6", "value": {"value": {"date": "2025-03-03"}}},
            {"cell": "A7", "value": 45688},
        ]),
    );
    assert_eq!(fmt(&b, "A2"), "yyyy-mm-dd");
    assert_eq!(fmt(&b, "A3"), "yyyy-mm-dd hh:mm:ss");
    assert_eq!(fmt(&b, "A4"), "yyyy-mm-dd");
    assert_eq!(fmt(&b, "A5"), "yyyy-mm-dd");
    assert_eq!(fmt(&b, "A6"), "yyyy-mm-dd");
    // A plain number is not a date: no format is added.
    assert_eq!(fmt(&b, "A7"), "General");
    // CSV export shows the date, not the serial 45688.
    let csv = xle_agent::call("export_csv", &[&b], &json!({"target": "Sheet1!A2:A2"})).unwrap().bytes.unwrap();
    assert_eq!(String::from_utf8(csv).unwrap().trim(), "2025-01-31");
}

#[test]
fn existing_and_explicit_date_formats_are_kept() {
    // An explicit number format in the edit wins.
    let b = set(
        &book(),
        json!([{"cell": "A2", "value": {"date": "2025-01-31"}, "style": {"number_format": "dd/mm/yyyy"}}]),
    );
    assert_eq!(fmt(&b, "A2"), "dd/mm/yyyy");
    // A cell that already shows dates keeps its format, and styles.xml is not touched again.
    let b2 = set(&b, json!([{"cell": "A2", "value": {"date": "2026-02-28"}}]));
    assert_eq!(fmt(&b2, "A2"), "dd/mm/yyyy");
    let styles = |x: &[u8]| {
        let mut wb = Workbook::open(x.to_vec()).unwrap();
        wb.read_part("xl/styles.xml").unwrap().unwrap()
    };
    assert_eq!(styles(&b), styles(&b2));
    // fill (named targets and cells) goes through the same path.
    let f = xle_agent::call("fill", &[&book()], &json!({"values": {"Sheet1!A9": {"date": "2025-12-31"}}}))
        .unwrap()
        .bytes
        .unwrap();
    assert_eq!(fmt(&f, "A9"), "yyyy-mm-dd");
}
